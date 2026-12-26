//! The application settings page (`Route::Settings`).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyView, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, Window, div, rems,
};
use irori_ui::components::{CapsuleTab, CapsuleTabs, PageHeader};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models, nav};

mod lazy;
mod routing;
mod search;
mod sections;
mod sidebar;
pub use lazy::SettingsMemory;
pub use sections::SettingsSection;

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
    pub(super) app_form: Entity<SettingsForm>,
    pub(super) defaults_form: Option<Entity<SettingsForm>>,
    pub(super) hud: Option<irori_ui::hooks::HudPanelHandle>,
    pub(super) log: Option<Entity<LogsHubView>>,
    pub(super) backup: Option<Entity<BackupPanel>>,
    pub(super) about_system: Option<Entity<AboutSystemPanel>>,
    pub(super) preview: Option<Entity<AppearancePreview>>,
    pub(super) storage: Option<Entity<StoragePanel>>,
    pub(super) storage_sub: Option<Subscription>,
    pub(super) wine_view: Option<AnyView>,
    pub(super) emulators_view: Option<AnyView>,
    pub(super) nav_focus: gpui_kit::FocusHandle,
    pub(super) content_focus: gpui_kit::FocusHandle,
    pub(super) images: Entity<irori_ui::art::LruImageCache>,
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
        let section = if section.supported_on_host() {
            section
        } else {
            SettingsSection::General
        };
        if self.section == SettingsSection::Logs
            && section != SettingsSection::Logs
            && let Some(log) = &self.log
        {
            log.update(cx, |l, cx| l.stop(cx));
        }
        if self.section == SettingsSection::Storage
            && section != SettingsSection::Storage
            && let Some(storage) = &self.storage
        {
            storage.update(cx, |s, cx| s.clear_image_cache(window, cx));
        }
        let section = if section == SettingsSection::Advanced {
            self.general_tab = "app";
            SettingsSection::General
        } else {
            section
        };
        if matches!(
            section,
            SettingsSection::GameDefaults | SettingsSection::PerformanceHud
        ) {
            self.defaults_expanded = true;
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
            }
            SettingsSection::Backup => {
                let _ = self.ensure_backup(window, cx);
            }
            SettingsSection::Logs => {
                let log = self.ensure_log(window, cx);
                log.update(cx, |l, cx| l.start(window, cx));
            }
            SettingsSection::About => {
                let about = self.ensure_about_system(cx);
                about.update(cx, |panel, cx| panel.ensure_loaded(window, cx));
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

    pub(super) fn set_query(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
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
        let defaults = self.ensure_defaults_form(window, cx);
        defaults.update(cx, |f, cx| {
            f.set_query(&q, cx);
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
                    crate::layout::supported_defaults_tabs()
                        .into_iter()
                        .filter(|t| matches!(t.id, "performance" | "gamescope"))
                        .map(|mut tab| {
                            if tab.id == "performance" {
                                tab.label_key = "settings.game.section.display_gpu";
                            }
                            tab
                        })
                        .collect(),
                    self.defaults_tab,
                ),
                _ => return None,
            };
        if tabs.len() <= 1 {
            return None;
        }
        let selected = tabs.iter().position(|tab| tab.id == current).unwrap_or(0);
        let tab_ids: Vec<&'static str> = tabs.iter().map(|tab| tab.id).collect();
        let warning = cx.theme().warning;
        let section = self.section;
        Some(
            div()
                .pb_2()
                .child(
                    CapsuleTabs::new(id)
                        .selected_index(selected)
                        .children(tabs.iter().map(|tab| {
                            let tab_id = tab.id;
                            let changed_dot = self
                                .changed_index
                                .as_ref()
                                .filter(|idx| idx.has_subtab(section, tab_id))
                                .map(|_| {
                                    div()
                                        .debug_selector(move || {
                                            format!("subtab-changed-dot-{tab_id}")
                                        })
                                        .flex_none()
                                        .size_1p5()
                                        .rounded_full()
                                        .bg(warning)
                                        .into_any_element()
                                });
                            CapsuleTab::new(t(tab.label_key))
                                .icon(tab.icon)
                                .opt_suffix(changed_dot)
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

    fn render_hud_reset_action(&self, cx: &mut Context<Self>) -> AnyElement {
        let app = models(cx).settings.read(cx).app.clone();
        let customized = crate::changed_defaults::hud_changed(&app);
        Button::new("hud-header-reset")
            .outline()
            .small()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::RotateCcw)
            .label(t("settings.game_defaults.reset"))
            .disabled(!customized)
            .on_click(|_, _, cx| {
                backend(cx).settings.update_app(|s| {
                    let cached_theme_colors = s.hud.cached_theme_colors.take();
                    s.hud = irori_core::GlobalHudSettings {
                        cached_theme_colors,
                        ..irori_core::GlobalHudSettings::default()
                    };
                    if cfg!(target_os = "linux") {
                        s.game.show_mangohud = false;
                    }
                    if cfg!(target_os = "macos") {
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
        } else if section == SettingsSection::Logs {
            v_flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .p_5()
                .children(self.log.clone())
                .into_any_element()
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
            SettingsSection::GameDefaults => Some(self.render_game_defaults_header_action(cx)),
            SettingsSection::Storage => {
                let storage = self.storage.as_ref()?;
                let s = storage.read(cx);
                let freeable = s.selected_cleanup_bytes();
                let show_free_up = freeable > 0 && !s.is_cleanup_tab();
                let loading = s.loading();
                let cleaning = s.cleaning();
                Some(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("storage-rescan")
                                .outline()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::RefreshCw)
                                .label(t("settings.storage.rescan"))
                                .loading(loading)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let storage = this.ensure_storage(window, cx);
                                    storage.update(cx, |s, cx| s.load(true, window, cx))
                                })),
                        )
                        .when(show_free_up, |row| {
                            row.child(
                                Button::new("storage-header-free-up")
                                    .primary()
                                    .rounded(CAPSULE_RADIUS)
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
        let content: AnyElement = if !searching
            && (section.is_embedded()
                || matches!(
                    section,
                    SettingsSection::Logs | SettingsSection::PerformanceHud
                )) {
            self.embedded_content(section, cx)
        } else if !searching && section == SettingsSection::Appearance {
            let wide_split = crate::appearance::use_wide_split(window);
            if wide_split {
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .w_full()
                    .max_w(rems(crate::appearance::APPEARANCE_SPLIT_MAX_W_REM))
                    .px_5()
                    .pt_4()
                    .gap_3()
                    .child(PageHeader::new(section.label()))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .items_stretch()
                            .gap_5()
                            .child(
                                div()
                                    .id("settings-content")
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .overflow_y_scrollbar()
                                    .child(v_flex().w_full().pb_10().child(self.app_form.clone())),
                            )
                            .child(
                                v_flex()
                                    .w(rems(crate::appearance::APPEARANCE_PREVIEW_RAIL_REM))
                                    .flex_shrink_0()
                                    .pt_2()
                                    .pb_6()
                                    .children(self.preview.clone()),
                            ),
                    )
                    .into_any_element()
            } else {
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
                                    .max_w(rems(crate::appearance::APPEARANCE_COMPACT_MAX_W_REM))
                                    .px_5()
                                    .pt_4()
                                    .pb_3()
                                    .gap_2()
                                    .child(PageHeader::new(section.label()))
                                    .children(self.preview.clone()),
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
                                    .max_w(rems(crate::appearance::APPEARANCE_COMPACT_MAX_W_REM))
                                    .px_5()
                                    .pt_2()
                                    .pb_10()
                                    .child(self.app_form.clone()),
                            ),
                    )
                    .into_any_element()
            }
        } else {
            let header_actions = (!searching).then(|| self.header_actions(cx)).flatten();
            let subtabs = (!searching
                && (section == SettingsSection::Controller
                    || (section == SettingsSection::GameDefaults
                        && matches!(self.defaults_tab, "performance" | "gamescope"))))
            .then(|| self.render_subtabs(cx))
            .flatten();
            let title = if searching {
                t("settings.common.search_results")
            } else {
                match section {
                    SettingsSection::General => crate::layout::GENERAL_TABS
                        .iter()
                        .find(|tab| tab.id == self.general_tab)
                        .map(|tab| t(tab.label_key)),
                    SettingsSection::GameDefaults => crate::layout::supported_defaults_tabs()
                        .iter()
                        .find(|tab| {
                            tab.id
                                == if self.defaults_tab == "gamescope" {
                                    "performance"
                                } else {
                                    self.defaults_tab
                                }
                        })
                        .map(|tab| t(tab.label_key)),
                    _ => None,
                }
                .unwrap_or_else(|| section.label())
            };
            let mut page_header = PageHeader::new(title);
            if let Some(actions) = header_actions {
                page_header = page_header.action(actions);
            }
            let header = Some(page_header);
            let opt_el = |el: Option<AnyElement>| el.unwrap_or_else(|| div().into_any_element());
            let body: AnyElement = if searching {
                self.render_search(cx)
            } else {
                match section {
                    SettingsSection::General
                    | SettingsSection::Appearance
                    | SettingsSection::Controller
                    | SettingsSection::Media
                    | SettingsSection::Advanced => self.app_form.clone().into_any_element(),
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
                    SettingsSection::About => {
                        opt_el(self.about_system.clone().map(IntoElement::into_any_element))
                    }
                    SettingsSection::WineManager
                    | SettingsSection::Emulators
                    | SettingsSection::Logs => div().into_any_element(),
                }
            };
            let max_width = if searching {
                rems(64.)
            } else {
                match section {
                    SettingsSection::Storage => rems(STORAGE_MAX_WIDTH_REM),
                    SettingsSection::Controller => {
                        rems(irori_ui::controller_ui::CONTROLLER_MAX_WIDTH_REM)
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
                                .children(header)
                                .children(subtabs),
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
                                .max_w(max_width)
                                .px_5()
                                .pt_3()
                                .pb_10()
                                .child(body),
                        ),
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
            .on_key_down(
                cx.listener(|this, ev: &gpui_kit::KeyDownEvent, window, cx| {
                    if ev.keystroke.key == "escape" && !this.query.is_empty() {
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
