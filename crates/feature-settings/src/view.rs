//! The application settings page (`Route::Settings`).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AnyView, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, rems,
};
use irori_settings_schema::GlobalHudSettings;
use irori_ui::components::PageHeader;
use irori_ui::focus_zones::{ZoneSlot, register_zone, track_zone_bounds};
use irori_ui::i18n::t;
use irori_ui::{backend, models, nav};

use gpui_kit::AppContext as _;
use irori_ui_dialogs::local_addons as addons;
mod families;
mod lazy;
mod routing;
mod search;
mod sidebar;
mod subtabs;
pub use irori_settings_registry::sections::SettingsSection;
pub use lazy::SettingsMemory;

use crate::about_system::AboutSystemPanel;
use crate::appearance::AppearancePreview;
use crate::backup::BackupPanel;
use crate::changed_defaults::ChangedSettingsIndex;
use crate::form::SettingsForm;
use crate::i18n::LanguageStamp;
use crate::logs::LogsHubView;
use crate::storage::{STORAGE_MAX_WIDTH_REM, StoragePanel};
use crate::widgets::CAPSULE_RADIUS;

/// The settings page: section navigation, a search field filtering every
/// field, and the selected section.
pub struct SettingsView {
    pub(super) section: SettingsSection,
    pub(super) defaults_expanded: bool,
    pub(super) general_tab: &'static str,
    pub(super) controller_tab: &'static str,
    pub(super) defaults_tab: &'static str,
    pub(super) search: Entity<InputState>,
    pub(super) query: String,
    search_return: Option<(String, bool)>,
    search_scroll: gpui_kit::ScrollHandle,
    pub(super) app_form: Entity<SettingsForm>,
    pub(super) defaults_form: Option<Entity<SettingsForm>>,
    pub(super) hud: Option<irori_ui::hooks::HudPanelHandle>,
    pub(super) log: Option<Entity<LogsHubView>>,
    pub(super) backup: Option<Entity<BackupPanel>>,
    pub(super) about_system: Option<Entity<AboutSystemPanel>>,
    pub(super) preview: Option<Entity<AppearancePreview>>,
    pub(super) packs_panel: Option<AnyView>,
    addons: Option<Entity<addons::Addons>>,
    pub(super) storage: Option<Entity<StoragePanel>>,
    pub(super) storage_sub: Option<Subscription>,
    pub(super) wine_view: Option<AnyView>,
    pub(super) emulators_view: Option<AnyView>,
    nav_scroll: gpui_kit::ScrollHandle,
    last_revealed: Option<usize>,
    pub(super) addons_view: Option<AnyView>,
    pub(super) nav_focus: gpui_kit::FocusHandle,
    pub(super) content_focus: gpui_kit::FocusHandle,
    pub(super) images: Entity<irori_ui::art::LruImageCache>,
    pub(super) only_changes: bool,
    pub(super) changed_index: Option<ChangedSettingsIndex>,
    pub(super) language: LanguageStamp,
    pub(super) _subscriptions: Vec<Subscription>,
}

impl SettingsView {
    /// The page opened on `section` (a [`SettingsSection`] route id).
    pub fn new(section: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_memory(section, None, window, cx)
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

    pub(super) fn embedded_view(&self, section: SettingsSection) -> Option<AnyView> {
        match section {
            SettingsSection::WineManager => self.wine_view.clone(),
            SettingsSection::Emulators => self.emulators_view.clone(),
            SettingsSection::Addons => self.addons_view.clone(),
            _ => None,
        }
    }

    fn hud_view(&self) -> Option<AnyView> {
        self.hud.as_ref().map(|h| h.view.clone())
    }

    /// The shared application-fields form (General, Appearance, Advanced).
    pub fn app_form(&self) -> &Entity<SettingsForm> {
        &self.app_form
    }

    #[cfg(test)]
    pub(crate) fn search_input(&self) -> Entity<InputState> {
        self.search.clone()
    }

    /// The game defaults form (lazily initialized on Game Defaults or search).
    pub fn defaults_form(&self) -> Option<&Entity<SettingsForm>> {
        self.defaults_form.as_ref()
    }

    #[cfg(test)]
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
        self.backup
            .as_ref()
            .expect("backup panel should be initialized before inspection")
    }

    /// Drop decoded preview and storage images when leaving `Route::Settings`.
    pub fn clear_inactive_caches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.images
            .update(cx, |images, cx| images.clear(Some(window), cx));
        if let Some(storage) = &self.storage {
            storage.update(cx, |s, cx| s.clear_image_cache(window, cx));
        }
        irori_ui::hooks::drop_frame_gen_cached_logos(window, cx);
    }

    #[cfg(test)]
    pub(crate) fn storage_panel(&self) -> Option<&Entity<StoragePanel>> {
        self.storage.as_ref()
    }

    fn set_subtab(&mut self, tab: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        match self.section {
            SettingsSection::General => self.general_tab = tab,
            SettingsSection::Controller => self.controller_tab = tab,
            SettingsSection::GameDefaults => self.defaults_tab = tab,
            _ => return,
        }
        self.open(self.section, false, window, cx);
    }

    pub(super) fn open(
        &mut self,
        section: SettingsSection,
        sync_nav: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prev = self.section;
        let section = match section {
            s if !s.supported_on_host() => SettingsSection::General,
            SettingsSection::Advanced => {
                self.general_tab = "app";
                SettingsSection::General
            }
            s => s,
        };
        if prev == SettingsSection::Logs
            && section != SettingsSection::Logs
            && let Some(log) = &self.log
        {
            log.update(cx, |l, cx| l.stop(cx));
        } else if prev == SettingsSection::Storage
            && section != SettingsSection::Storage
            && let Some(storage) = &self.storage
        {
            storage.update(cx, |s, cx| s.clear_image_cache(window, cx));
        }
        self.defaults_expanded |= matches!(
            section,
            SettingsSection::GameDefaults | SettingsSection::PerformanceHud
        );
        self.section = section;
        self.search_return = (self.only_changes || !self.query.trim().is_empty())
            .then(|| (self.query.clone(), self.only_changes));
        self.only_changes = false;
        if !self.query.is_empty() {
            self.query.clear();
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
        }
        let embedded = match section {
            SettingsSection::Storage => Some((crate::registry::FieldSection::General, "folders")),
            SettingsSection::GameDefaults if self.defaults_tab == "wine" => {
                Some((crate::registry::FieldSection::Advanced, "wine"))
            }
            _ => None,
        };
        if let Some((fs, tab)) = embedded {
            self.app_form.update(cx, |f, cx| {
                f.set_sections(vec![fs], cx);
                f.set_subtab(Some(tab), cx);
            });
        } else if let Some(fs) = section.field_section() {
            let subtab = match section {
                SettingsSection::General => Some(self.general_tab),
                SettingsSection::Controller => Some(self.controller_tab),
                SettingsSection::Media => Some("artwork"),
                SettingsSection::Advanced => Some("system"),
                _ => None,
            };
            self.app_form.update(cx, |f, cx| {
                let sections =
                    if matches!(section, SettingsSection::General | SettingsSection::Media) {
                        vec![
                            crate::registry::FieldSection::General,
                            crate::registry::FieldSection::Advanced,
                        ]
                    } else {
                        vec![fs]
                    };
                f.set_sections(sections, cx);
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
            SettingsSection::Addons => {
                if self.addons_view.is_none() {
                    self.addons_view = irori_ui::hooks::addons_view(window, cx);
                }
                if self.addons_view.is_none() {
                    self.addons
                        .get_or_insert_with(|| cx.new(|_| addons::Addons::default()))
                        .update(cx, |panel, cx| panel.refresh(window, cx));
                }
            }
            SettingsSection::GameDefaults => {
                let sections = crate::layout::defaults_sections_for_tab(self.defaults_tab).to_vec();
                let tab = self.defaults_tab;
                let defaults = self.ensure_defaults_form(window, cx);
                defaults.update(cx, |f, cx| {
                    f.set_sections(sections, cx);
                    f.set_subtab(Some(tab), cx);
                    f.load_wine_versions(window, cx);
                });
                self.probe_linux_hud_env(window, cx);
            }
            SettingsSection::PerformanceHud => {
                let _ = self.ensure_hud(window, cx);
            }
            SettingsSection::Appearance => {
                let _ = self.ensure_preview(cx);
                self.ensure_packs_panel(window, cx);
            }
            SettingsSection::Backup => {
                let _ = self.ensure_backup(window, cx);
            }
            SettingsSection::Logs => self
                .ensure_log(window, cx)
                .update(cx, |l, cx| l.start(window, cx)),
            SettingsSection::About => self
                .ensure_about_system(cx)
                .update(cx, |p, cx| p.ensure_loaded(window, cx)),
            SettingsSection::Storage => self
                .ensure_storage(window, cx)
                .update(cx, |s, cx| s.ensure_loaded(window, cx)),
            _ => {}
        }
        if section != prev
            && !self.nav_focus.contains_focused(window, cx)
            && !self.search.focus_handle(cx).is_focused(window)
        {
            self.content_focus.focus(window, cx);
        }
        if sync_nav {
            let route = match section {
                SettingsSection::General => self.general_tab.into(),
                SettingsSection::Media if self.app_form.read(cx).playback_selected() => {
                    "media/display".into()
                }
                SettingsSection::GameDefaults => {
                    format!("game-defaults/{}", self.defaults_tab).into()
                }
                SettingsSection::Controller => format!("controller/{}", self.controller_tab).into(),
                _ => section.id().into(),
            };
            self.sync_settings_route(nav::Route::Settings(route), cx);
        }
        cx.notify();
    }

    fn sync_settings_route(&self, target: nav::Route, cx: &mut Context<Self>) {
        let navigator = nav::navigator(cx);
        let should_sync = {
            let current = navigator.read(cx).current();
            current.section() == "settings" && current != &target
        };
        if should_sync {
            navigator.update(cx, |n, cx| n.replace(target, cx));
        }
    }

    pub(super) fn set_query(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        if query.trim() == self.query.trim() {
            self.query = query;
            return;
        }
        self.search_scroll.set_offset(Default::default());
        self.query = query;
        self.apply_search(window, cx);
    }

    fn apply_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_return = None;
        if !self.only_changes && self.query.trim().is_empty() {
            let section = self.section;
            self.query.clear();
            self.open(section, false, window, cx);
            return;
        }
        let q = self.query.trim().to_owned();
        let only = self.only_changes;
        self.app_form
            .update(cx, |f, cx| f.search_settings(&q, only, cx));
        let defaults = self.ensure_defaults_form(window, cx);
        defaults.update(cx, |f, cx| {
            f.search_settings(&q, only, cx);
            f.load_wine_versions(window, cx);
        });
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn show_sysinfo_for_test(
        &mut self,
        info: std::sync::Arc<irori_runtime::sysinfo::SystemInfo>,
        displays: std::sync::Arc<irori_services::displays::DisplayReport>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let about = self.ensure_about_system(cx);
        about.update(cx, |p, cx| p.show_sysinfo_for_test(info, displays, cx));
        self.open(SettingsSection::About, false, window, cx);
    }

    #[cfg(test)]
    pub(crate) fn about_system_panel(&self) -> &Entity<AboutSystemPanel> {
        self.about_system
            .as_ref()
            .expect("about system panel should be initialized before inspection")
    }

    fn render_hud_reset_action(&self, cx: &mut Context<Self>) -> AnyElement {
        let app = models(cx).settings.read(cx).app.clone();
        let customized = crate::changed_defaults::hud_changed(&app);
        Button::new("hud-header-reset")
            .outline()
            .small()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::RotateCcw)
            .label(t("settings.hud.reset_overlay"))
            .disabled(!customized)
            .on_click(|_, _, cx| {
                backend(cx).settings.update_app(|s| {
                    let cached_theme_colors = s.hud.cached_theme_colors.take();
                    s.hud = GlobalHudSettings {
                        cached_theme_colors,
                        ..GlobalHudSettings::default()
                    };
                    if cfg!(target_os = "linux") {
                        s.game.show_mangohud = false;
                    }
                    if cfg!(any(target_os = "macos", target_os = "linux")) {
                        s.game.show_fps = false;
                    }
                });
            })
            .into_any_element()
    }

    fn embedded_content(&self, section: SettingsSection, cx: &mut Context<Self>) -> AnyElement {
        if section.is_embedded() {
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
        } else {
            v_flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .w_full()
                .max_w(rems(84.))
                .px_5()
                .pt_4()
                .pb_4()
                .gap_2()
                .child(PageHeader::new(section.label()).action(self.render_hud_reset_action(cx)))
                .child(div().flex_1().min_h_0().children(self.hud_view()))
                .into_any_element()
        }
    }

    fn header_actions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        match self.section {
            SettingsSection::Controller
                if self.controller_tab == "test"
                    || (self.controller_tab == "overview"
                        && cx
                            .try_global::<irori_ui::hooks::Hooks>()
                            .is_none_or(|h| h.button_map_panel.is_none())) =>
            {
                let testing = self.controller_tab == "test";
                Some(
                    Button::new("controller-open-test")
                        .debug_selector(|| "controller-open-test".into())
                        .small()
                        .outline()
                        .rounded_full()
                        .label(t(if testing {
                            "settings.subtab.controller.overview"
                        } else {
                            "settings.subtab.controller.test"
                        }))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.set_subtab(if testing { "overview" } else { "test" }, w, cx)
                        }))
                        .into_any_element(),
                )
            }
            SettingsSection::GameDefaults => Some(self.render_game_defaults_header_action(cx)),
            _ => None,
        }
    }
}

impl SettingsView {
    fn settings_content(
        &self,
        body: AnyElement,
        width: gpui_kit::Rems,
        searching: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        if !searching && self.section == SettingsSection::Logs {
            return div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .p_4()
                .child(body)
                .into_any_element();
        }
        let content = v_flex()
            .w_full()
            .max_w(width)
            .px_5()
            .pt_3()
            .pb_10()
            .child(body);
        let pane = div().flex_1().min_w_0().min_h_0();
        if matches!(
            self.section,
            SettingsSection::Media | SettingsSection::General | SettingsSection::Appearance
        ) || searching
            || (self.section == SettingsSection::GameDefaults && self.defaults_tab == "wine")
        {
            let app = self.app_form.read(cx);
            let scroll = if searching {
                &self.search_scroll
            } else if self.section == SettingsSection::Media {
                app.media_scroll()
            } else {
                app.preference_scroll()
            };
            pane.relative()
                .child(
                    div()
                        .id("settings-pane-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .child(content),
                )
                .vertical_scrollbar(scroll)
                .into_any_element()
        } else {
            pane.id("settings-content")
                .overflow_y_scrollbar()
                .child(content)
                .into_any_element()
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
        let searching = self.only_changes || !self.query.trim().is_empty();
        let section = self.section;
        let subtab = match section {
            SettingsSection::General => self.general_tab,
            SettingsSection::Controller => self.controller_tab,
            SettingsSection::GameDefaults => self.defaults_tab,
            _ => section.id(),
        };
        let content: AnyElement = if !searching
            && (section.is_embedded() || matches!(section, SettingsSection::PerformanceHud))
            && !(section == SettingsSection::Addons && self.addons_view.is_none())
        {
            self.embedded_content(section, cx)
        } else {
            let header_actions = (!searching).then(|| self.header_actions(cx)).flatten();
            let subtabs = (!searching)
                .then(|| self.render_subtabs(cx).or_else(|| self.family_tabs(cx)))
                .flatten();
            let title = if searching {
                t("settings.common.search_results")
            } else if self.in_system() {
                t("settings.group.system")
            } else if section == SettingsSection::Media {
                t("settings.group.library")
            } else {
                let id = match (section, subtab) {
                    (SettingsSection::GameDefaults, "gamescope") => "performance",
                    _ => subtab,
                };
                let label = |tabs: &[crate::layout::SubTab]| {
                    tabs.iter()
                        .find(|tab| tab.id == id)
                        .map(|tab| t(tab.label_key))
                };
                match section {
                    SettingsSection::General => label(crate::layout::GENERAL_TABS),
                    SettingsSection::GameDefaults => {
                        label(&crate::layout::supported_defaults_tabs())
                    }
                    _ => None,
                }
                .unwrap_or_else(|| section.label())
            };
            let mut page_header = PageHeader::new(title);
            if !searching && section == SettingsSection::GameDefaults {
                page_header = page_header.description(t("settings.nav.default_scope"));
            }
            if let Some(actions) = header_actions {
                page_header = page_header.action(actions);
            }
            let opt_el = |el: Option<AnyElement>| el.unwrap_or_else(|| div().into_any_element());
            let body: AnyElement = if searching {
                self.render_search(cx)
            } else {
                match section {
                    SettingsSection::Appearance => v_flex()
                        .w_full()
                        .gap_3()
                        .children(self.preview.clone())
                        .child(self.app_form.clone())
                        .children(self.packs_panel.clone().map(|panel| {
                            div()
                                .id("settings-appearance-packs-panel")
                                .debug_selector(|| "settings-appearance-packs-panel".into())
                                .w_full()
                                .min_w_0()
                                .child(panel)
                        }))
                        .into_any_element(),
                    SettingsSection::General
                    | SettingsSection::Controller
                    | SettingsSection::Media
                    | SettingsSection::Advanced => self.app_form.clone().into_any_element(),
                    SettingsSection::Addons => {
                        opt_el(self.addons.clone().map(IntoElement::into_any_element))
                    }
                    SettingsSection::Storage => {
                        opt_el(self.storage.clone().map(IntoElement::into_any_element))
                    }
                    SettingsSection::GameDefaults => self.render_game_defaults_body(cx),
                    SettingsSection::PerformanceHud => {
                        opt_el(self.hud_view().map(IntoElement::into_any_element))
                    }
                    SettingsSection::Backup => {
                        opt_el(self.backup.clone().map(IntoElement::into_any_element))
                    }
                    SettingsSection::Logs => {
                        opt_el(self.log.clone().map(IntoElement::into_any_element))
                    }
                    SettingsSection::About => {
                        opt_el(self.about_system.clone().map(IntoElement::into_any_element))
                    }
                    _ => div().into_any_element(),
                }
            };
            let max_width = if searching {
                rems(64.)
            } else {
                match section {
                    SettingsSection::Storage => rems(STORAGE_MAX_WIDTH_REM),
                    SettingsSection::Controller => {
                        rems(irori_ui_dialogs::controller_ui::CONTROLLER_MAX_WIDTH_REM)
                    }
                    SettingsSection::GameDefaults => rems(84.),
                    SettingsSection::About => rems(72.),
                    _ => rems(64.),
                }
            };
            let hairline = irori_ui::surface::hairline_color(cx);
            v_flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(hairline)
                        .child(
                            v_flex()
                                .w_full()
                                .max_w(max_width)
                                .px_5()
                                .pt_4()
                                .pb_1p5()
                                .gap_2()
                                .child(page_header)
                                .children(subtabs),
                        ),
                )
                .child(self.settings_content(body, max_width, searching, cx))
                .into_any_element()
        };
        register_zone(ZoneSlot::SubNav, &self.nav_focus, window, cx);
        register_zone(ZoneSlot::Content, &self.content_focus, window, cx);
        h_flex()
            .image_cache(self.images.clone())
            .id("settings")
            .size_full()
            .items_stretch()
            .on_key_down(
                cx.listener(|this, ev: &gpui_kit::KeyDownEvent, window, cx| {
                    if ev.keystroke.key == "escape" && (this.only_changes || !this.query.is_empty())
                    {
                        this.clear_search(window, cx);
                    }
                }),
            )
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
            .on_action(
                cx.listener(|this, _: &irori_ui::focus_zones::FocusSearch, window, cx| {
                    this.search.update(cx, |s, cx| s.focus(window, cx));
                }),
            )
            .child(self.render_nav(cx))
            .child(irori_ui::motion::content_in(
                (subtab, section as usize),
                div()
                    .relative()
                    .track_focus(&self.content_focus)
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .flex()
                    .child(content)
                    .child(track_zone_bounds(ZoneSlot::Content)),
            ))
    }
}

#[cfg(test)]
mod tests;
