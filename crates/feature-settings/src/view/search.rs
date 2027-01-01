//! Global settings search results view for [`SettingsView`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Selectable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _,
};
use irori_ui::components::EmptyState;
use irori_ui::i18n::{t, t_args};
use irori_ui::nav;

use crate::i18n::english;
use crate::widgets::{CAPSULE_RADIUS, group_heading};

use super::{SettingsSection, SettingsView};

const STORES_KEYWORDS: &str = "lojas contas entrar vincular conectar desconectar desvincular stores accounts login sign in logout disconnect unlink auto-detect startup store epic gog amazon zoom itch xbox steam friends turn off region market country microsoft store launchers deals comet galaxy presence online status eos overlay egl sync import heroic lutris bottles faugus playnite auto-sync";
const CONFIG_FOLDER_KEYWORDS: &str =
    "settings folder config directory open json state irori appdata";
const HIGHLIGHT_CHANGED_KEYWORDS: &str =
    "highlight changed settings modified non-default default defaults diff reset kde";

fn matches_folded(q: &str, text: &str) -> bool {
    let hay = irori_services::search::fold(text);
    q.split(' ').all(|tok| hay.contains(tok))
}

fn section_matches_query(s: SettingsSection, q: &str) -> bool {
    if s == SettingsSection::Advanced {
        return false;
    }
    let extra = if s == SettingsSection::Media {
        format!(
            " {} {} {} capas imagens musica previews",
            t("settings.media.display"),
            t("settings.nav.metadata"),
            t("settings.media.playback")
        )
    } else if s == SettingsSection::Logs {
        format!(
            " {} {}",
            t("settings.logs.write_diagnostic"),
            t("settings.logs.logs_folder")
        )
    } else {
        String::new()
    };
    matches_folded(
        q,
        &format!(
            "{} {} {}{}",
            s.label(),
            s.english_label(),
            s.search_keywords(),
            extra
        ),
    )
}

fn general_matches(q: &str) -> Vec<crate::layout::SubTab> {
    crate::layout::GENERAL_TABS
        .iter()
        .copied()
        .filter(|tab| {
            tab.id != "app"
                && !q.is_empty()
                && matches_folded(
                    q,
                    &format!("{} {} {}", t(tab.label_key), english(tab.label_key), tab.id),
                )
        })
        .collect()
}
fn match_action(q: &str, key: &str, tip_key: Option<&str>, kw: &str) -> bool {
    let tip = tip_key.map(t).unwrap_or_default();
    matches_folded(q, &format!("{} {} {} {kw}", t(key), english(key), tip))
}

fn match_specials(q: &str) -> (bool, bool, bool) {
    if q.is_empty() {
        return (false, false, false);
    }
    (
        match_action(
            q,
            "settings.nav.highlight_changed",
            Some("settings.nav.highlight_changed_tip"),
            HIGHLIGHT_CHANGED_KEYWORDS,
        ),
        match_action(q, "settings.page.stores", None, STORES_KEYWORDS),
        match_action(
            q,
            "settings.nav.settings_folder",
            None,
            CONFIG_FOLDER_KEYWORDS,
        ),
    )
}

fn search_chip(id: &'static str, icon: IconName, label: gpui_kit::SharedString) -> Button {
    Button::new(id)
        .debug_selector(move || id.to_string())
        .outline()
        .rounded(CAPSULE_RADIUS)
        .icon(icon)
        .label(label)
}

impl SettingsView {
    pub(super) fn clear_search(&mut self, window: &mut gpui_kit::Window, cx: &mut Context<Self>) {
        if self.query.is_empty() {
            return;
        }
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.set_query(String::new(), window, cx);
    }

    pub(super) fn open_first_search_match(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        let q = irori_services::search::fold(&self.query);
        if q.is_empty() {
            return;
        }
        let (highlight, stores, folder) = match_specials(&q);
        if highlight {
            self.toggle_highlight_changed(cx);
            return;
        }
        if stores {
            irori_ui::hooks::request_stores_tab("stores", cx);
            nav::navigate(nav::Route::Stores, cx);
            return;
        }
        if folder {
            crate::form::open_config_folder(window, cx);
            return;
        }
        if let Some(tab) = general_matches(&q).first() {
            self.general_tab = tab.id;
            self.open(SettingsSection::General, true, window, cx);
            return;
        }
        if let Some(section) = SettingsSection::ALL
            .into_iter()
            .filter(|s| s.supported_on_host())
            .find(|&s| section_matches_query(s, &q))
        {
            self.open(section, true, window, cx);
            return;
        }
        let first_field = self.app_form.read(cx).first_visible_field().or_else(|| {
            self.defaults_form
                .as_ref()
                .and_then(|f| f.read(cx).first_visible_field())
        });
        if let Some(spec) = first_field {
            self.jump_to_field(spec.path, window, cx);
        }
    }

    pub(super) fn render_search(&self, cx: &mut Context<Self>) -> AnyElement {
        let q = irori_services::search::fold(&self.query);
        let (highlight_changed_match, stores_match, config_folder_match) = match_specials(&q);
        let pages: Vec<SettingsSection> = if q.is_empty() {
            Vec::new()
        } else {
            SettingsSection::ALL
                .into_iter()
                .filter(|s| s.supported_on_host() && section_matches_query(*s, &q))
                .collect()
        };
        let count = self.app_form.read(cx).visible_count()
            + self
                .defaults_form
                .as_ref()
                .map_or(0, |f| f.read(cx).visible_count());
        let direct = general_matches(&q);
        let has_pages = !direct.is_empty()
            || !pages.is_empty()
            || stores_match
            || config_folder_match
            || highlight_changed_match;
        if count == 0 && !has_pages {
            return EmptyState::new(
                IconName::Search,
                t_args("settings.common.no_match", &[("query", self.query.trim())]),
            )
            .description(t("settings.search.empty_hint"))
            .into_any_element();
        }
        let highlight_on = self.changed_index.is_some();
        v_flex()
            .w_full()
            .when(has_pages, |v| {
                v.child(group_heading(t("settings.search.pages"), cx))
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .when(highlight_changed_match, |row| {
                                row.child(
                                    search_chip(
                                        "search-page-highlight-changed",
                                        IconName::Settings,
                                        t("settings.nav.highlight_changed"),
                                    )
                                    .selected(highlight_on)
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.toggle_highlight_changed(cx);
                                        },
                                    )),
                                )
                            })
                            .when(stores_match, |row| {
                                row.child(
                                    search_chip(
                                        "search-page-stores",
                                        IconName::Store,
                                        t("settings.page.stores"),
                                    )
                                    .on_click(|_, _, cx| {
                                        irori_ui::hooks::request_stores_tab("stores", cx);
                                        nav::navigate(nav::Route::Stores, cx)
                                    }),
                                )
                            })
                            .when(config_folder_match, |row| {
                                row.child(
                                    search_chip(
                                        "search-page-config-folder",
                                        IconName::FolderOpen,
                                        t("settings.nav.settings_folder"),
                                    )
                                    .on_click(
                                        |_, window, cx| crate::form::open_config_folder(window, cx),
                                    ),
                                )
                            })
                            .children(direct.into_iter().map(|tab| {
                                Button::new(ElementId::Name(
                                    format!("search-page-{}", tab.id).into(),
                                ))
                                .outline()
                                .rounded(CAPSULE_RADIUS)
                                .icon(tab.icon)
                                .label(t(tab.label_key))
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.general_tab = tab.id;
                                        this.open(SettingsSection::General, true, window, cx)
                                    },
                                ))
                            }))
                            .children(pages.into_iter().map(|s| {
                                Button::new(ElementId::Name(
                                    format!("search-page-{}", s.id()).into(),
                                ))
                                .debug_selector(move || format!("search-page-{}", s.id()))
                                .outline()
                                .rounded(CAPSULE_RADIUS)
                                .icon(s.icon())
                                .label(s.label())
                                .on_click(cx.listener(
                                    move |this, _, window, cx| this.open(s, true, window, cx),
                                ))
                            })),
                    )
            })
            .child(self.app_form.clone())
            .children(self.defaults_form.clone())
            .into_any_element()
    }
}
