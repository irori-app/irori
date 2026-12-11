//! Primary toolbar and quick-filter strip renderers for [`RecompsSection`].

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::select::Select;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_core::HostPlatform;
use irori_recomp_api::CatalogEntry;
use irori_ui::components::SectionTitle;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, icon_halo};

use crate::common::{
    capsule_input, notify_success, segmented_pill, segmented_track, tonal_pill_surface,
    wrapped_tooltip,
};

use super::actions::DisplayGroup;
use super::folders::{add_recomp_sources, open_recomp_folders_dialog};
use super::query::{FilterState, StoreSnapshot, filter_and_sort, is_console_entry};
use super::{
    ALL_ORIGINS_VALUE, FEATURED_DEFAULT_VISIBLE, FEATURED_LIMIT, PAGE, QUICK_ORIGIN_LIMIT,
    RecompsSection, ViewMode,
};

fn native_filter_label() -> SharedString {
    match HostPlatform::current() {
        HostPlatform::Linux => t("manage.recomps.filter.linux_only"),
        HostPlatform::Mac => t("manage.recomps.filter.macos_only"),
        HostPlatform::Windows => t("manage.recomps.filter.native_only"),
    }
}

impl RecompsSection {
    /// Primary toolbar: capsule search input, sort select, segmented layout
    /// switcher, capsule ROM folders trigger, and catalog refresh.
    pub(super) fn render_toolbar(
        &self,
        ready_count: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (muted, primary) = {
            let theme = cx.theme();
            (theme.muted_foreground, theme.primary)
        };
        let rom_label = if ready_count > 0 {
            t_args(
                "manage.recomps.action.rom_folders_ready",
                &[("count", &ready_count.to_string())],
            )
        } else {
            t("manage.recomps.action.rom_folders")
        };
        let reload_tip = t("manage.recomps.action.reload");
        let search_icon = Icon::new(IconName::Search)
            .small()
            .text_color(muted)
            .into_any_element();

        h_flex()
            .flex_wrap()
            .items_center()
            .gap_2p5()
            .child(div().flex_1().min_w(rems(14.)).child(capsule_input(
                &self.search_input,
                Some(search_icon),
                true,
                true,
                window,
                cx,
            )))
            .child(
                div()
                    .w(rems(11.5))
                    .child(Select::new(&self.sort_select).small()),
            )
            .child(
                segmented_track(cx).id("recomp-layout").children(
                    [
                        ("recomp-layout-grid", IconName::LayoutGrid, ViewMode::Grid),
                        ("recomp-layout-wide", IconName::Rows3, ViewMode::Wide),
                        ("recomp-layout-list", IconName::List, ViewMode::List),
                    ]
                    .into_iter()
                    .map(|(id, icon, mode)| {
                        let label = mode.label();
                        let sel = id.to_string();
                        let active = self.layout == mode;
                        segmented_pill(id, active, primary, cx)
                            .debug_selector(move || sel.clone())
                            .px_2()
                            .tooltip(move |w, cx| wrapped_tooltip(label.clone(), w, cx))
                            .child(Icon::new(icon).small())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.layout = mode;
                                this.persist_prefs(cx);
                                cx.notify();
                            }))
                    }),
                ),
            )
            .child(
                Button::new("recomp-folders-btn")
                    .outline()
                    .small()
                    .rounded_full()
                    .icon(IconName::FolderOpen)
                    .label(rom_label)
                    .on_click(|_, window, cx| {
                        open_recomp_folders_dialog(window, cx);
                    }),
            )
            .child(
                Button::new("recomp-reload")
                    .ghost()
                    .small()
                    .rounded_full()
                    .icon(IconName::RefreshCw)
                    .loading(self.reloading)
                    .tooltip(reload_tip.clone())
                    .accessibility_label(reload_tip)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.fetch_catalog(true, window, cx);
                    })),
            )
            .into_any_element()
    }

    /// Secondary strip: segmented `All | Consoles | PC` scope, top console
    /// tonal chips (hiding zero counts), searchable `All platforms` picker,
    /// and right-aligned `Linux only` toggle (hidden on Windows).
    pub(super) fn render_filter_strip(
        &self,
        active_filters: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (primary, fg, success, warning, mono) = {
            let theme = cx.theme();
            (
                theme.primary,
                theme.foreground,
                theme.success,
                theme.warning,
                theme.mono_font_family.clone(),
            )
        };
        let border = hairline_color(cx);
        let show_native_toggle = !cfg!(windows);
        let quick_consoles: Vec<(String, String, usize)> = self
            .origin_counts
            .iter()
            .filter(|(id, _, count)| *count > 0 && !id.eq_ignore_ascii_case("pc"))
            .take(QUICK_ORIGIN_LIMIT)
            .cloned()
            .collect();

        let pc_selected = !self.coming_soon_only
            && self
                .selected_origin
                .as_deref()
                .is_some_and(|o| o.eq_ignore_ascii_case("pc"));
        let all_scope_active =
            !self.coming_soon_only && !self.consoles_only && self.selected_origin.is_none();
        let consoles_scope_active =
            !self.coming_soon_only && self.consoles_only && self.selected_origin.is_none();
        let soon_count = self.soon_groups.len();
        let soon_label = t_args(
            "manage.recomps.scope.coming_soon",
            &[("count", &soon_count.to_string())],
        );

        h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .child(
                segmented_track(cx)
                    .id("recomp-scope")
                    .child(
                        segmented_pill("recomp-scope-all", all_scope_active, primary, cx)
                            .debug_selector(|| "recomp-scope-all".to_string())
                            .child(t("manage.recomps.scope.all"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.select_scope_all(window, cx);
                            })),
                    )
                    .child(
                        segmented_pill("recomp-scope-consoles", consoles_scope_active, primary, cx)
                            .debug_selector(|| "recomp-scope-consoles".to_string())
                            .child(Icon::new(IconName::Gamepad2).xsmall())
                            .child(t("manage.recomps.scope.consoles"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.select_scope_consoles(window, cx);
                            })),
                    )
                    .child(
                        segmented_pill("recomp-scope-pc", pc_selected, primary, cx)
                            .debug_selector(|| "recomp-scope-pc".to_string())
                            .child(Icon::new(IconName::Monitor).xsmall())
                            .child(t("manage.recomps.scope.pc"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.select_origin(Some("pc".to_string()), window, cx);
                            })),
                    )
                    .when(soon_count > 0, |track| {
                        track.child(
                            segmented_pill("recomp-scope-soon", self.coming_soon_only, warning, cx)
                                .debug_selector(|| "recomp-scope-soon".to_string())
                                .child(Icon::new(IconName::Clock).xsmall())
                                .child(soon_label)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.select_scope_coming_soon(window, cx);
                                })),
                        )
                    }),
            )
            .when(!quick_consoles.is_empty(), |row| {
                row.child(div().w(px(1.)).h(rems(1.)).mx_0p5().bg(border))
                    .children(quick_consoles.into_iter().map(|(id, label, count)| {
                        let active = self.selected_origin.as_deref() == Some(id.as_str());
                        let id_click = id.clone();
                        let pill_id = format!("recomp-origin-{id}");
                        let count_bg = if active {
                            primary.opacity(0.20)
                        } else {
                            fg.opacity(0.07)
                        };
                        tonal_pill_surface(
                            ElementId::Name(pill_id.clone().into()),
                            active,
                            primary,
                            cx,
                        )
                        .debug_selector(move || pill_id.clone())
                        .child(label)
                        .child(
                            div()
                                .px_1p5()
                                .rounded_full()
                                .bg(count_bg)
                                .font_family(mono.clone())
                                .text_xs()
                                .child(count.to_string()),
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                let next =
                                    if this.selected_origin.as_deref() == Some(id_click.as_str()) {
                                        None
                                    } else {
                                        Some(id_click.clone())
                                    };
                                this.select_origin(next, window, cx);
                            },
                        ))
                    }))
            })
            .when(self.origin_counts.len() > QUICK_ORIGIN_LIMIT, |row| {
                row.child(
                    div().w(rems(12.)).child(
                        Select::new(&self.origin_select)
                            .xsmall()
                            .menu_width(rems(16.))
                            .search_placeholder(t("manage.recomps.origins.search_placeholder")),
                    ),
                )
            })
            .child(div().flex_1().min_w(rems(0.5)))
            .when(active_filters, |row| {
                row.child(
                    Button::new("recomp-clear-filters-bar")
                        .debug_selector(|| "recomp-clear-filters-bar".to_string())
                        .ghost()
                        .xsmall()
                        .rounded_full()
                        .icon(IconName::X)
                        .label(t("manage.recomps.action.clear_filters"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.clear_filters(window, cx);
                        })),
                )
            })
            .when(show_native_toggle, |row| {
                let active = self.native_only;
                row.child(
                    tonal_pill_surface("recomp-native-only", active, success, cx)
                        .debug_selector(|| "recomp-native-only".to_string())
                        .child(div().w(rems(0.45)).h(rems(0.45)).rounded_full().bg(success))
                        .child(native_filter_label())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.native_only = !this.native_only;
                            this.visible = PAGE;
                            this.persist_prefs(cx);
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }

    /// 1-click multi-disk ROM discovery banner shown when unlinked ROM folders
    /// with games are found on the user's home directory or mounted drives.
    pub(super) fn render_discovered_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.banner_dismissed || self.discovered_rom_folders.is_empty() {
            return None;
        }
        let (primary, fg, muted, radius) = {
            let theme = cx.theme();
            (
                theme.primary,
                theme.foreground,
                theme.muted_foreground,
                theme.radius_lg,
            )
        };
        let count = self.discovered_rom_folders.len();
        let preview = self
            .discovered_rom_folders
            .iter()
            .take(2)
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let msg = if count == 1 {
            t_args("manage.recomps.banner.detected_one", &[("paths", &preview)])
        } else {
            t_args(
                "manage.recomps.banner.detected_many",
                &[("count", &count.to_string()), ("paths", &preview)],
            )
        };
        let folders_to_link = self.discovered_rom_folders.clone();

        Some(
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .px_3p5()
                .py_2()
                .rounded(radius)
                .border_1()
                .border_color(primary.opacity(0.32))
                .bg(primary.opacity(0.08))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_2p5()
                        .child(icon_halo(IconName::FolderSearch, primary, rems(1.5), cx))
                        .child(div().text_xs().text_color(fg).truncate().child(msg)),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Button::new("recomp-banner-link")
                                .primary()
                                .xsmall()
                                .rounded_full()
                                .icon(IconName::Link)
                                .label(t("manage.recomps.banner.link_cta"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let linked_count = folders_to_link.len();
                                    add_recomp_sources(folders_to_link.clone(), cx);
                                    this.discovered_rom_folders.clear();
                                    this.banner_dismissed = true;
                                    notify_success(
                                        t_args(
                                            "manage.recomps.banner.linked_ok",
                                            &[("count", &linked_count.to_string())],
                                        ),
                                        window,
                                        cx,
                                    );
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("recomp-banner-dismiss")
                                .ghost()
                                .xsmall()
                                .compact()
                                .rounded_full()
                                .icon(IconName::X)
                                .text_color(muted)
                                .accessibility_label(t("manage.recomps.banner.dismiss"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.banner_dismissed = true;
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element(),
        )
    }

    /// Popular & Featured section heading with optional Show all / Show top 3 toggle.
    pub(super) fn render_featured_header(
        &self,
        featured_total: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let can_expand = featured_total > FEATURED_DEFAULT_VISIBLE;
        let toggle_label = if self.featured_expanded {
            t("manage.recomps.featured.show_less")
        } else {
            t_args(
                "manage.recomps.featured.show_all",
                &[("count", &featured_total.to_string())],
            )
        };
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .child(SectionTitle::new(t("manage.recomps.section.popular")))
            .when(can_expand, |row| {
                row.child(
                    Button::new("recomp-featured-toggle")
                        .debug_selector(|| "recomp-featured-toggle".to_string())
                        .ghost()
                        .xsmall()
                        .rounded_full()
                        .label(toggle_label)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.featured_expanded = !this.featured_expanded;
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }

    pub(super) fn has_active_filters(&self) -> bool {
        !self.query.trim().is_empty()
            || self.selected_origin.is_some()
            || self.native_only
            || self.consoles_only
            || self.coming_soon_only
    }

    pub(super) fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self._search_debounce = None;
        self.query.clear();
        self.selected_origin = None;
        self.native_only = false;
        self.consoles_only = false;
        self.coming_soon_only = false;
        self.visible = PAGE;
        self.origin_select.update(cx, |select, cx| {
            select.set_selected_index(Some(IndexPath::default().row(0)), window, cx);
        });
        self.persist_prefs(cx);
        cx.notify();
    }

    pub(super) fn select_scope_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.consoles_only = false;
        self.coming_soon_only = false;
        self.selected_origin = None;
        self.visible = PAGE;
        self.origin_select.update(cx, |select, cx| {
            select.set_selected_index(Some(IndexPath::default().row(0)), window, cx);
        });
        self.persist_prefs(cx);
        cx.notify();
    }

    pub(super) fn select_scope_consoles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.consoles_only = true;
        self.coming_soon_only = false;
        self.selected_origin = None;
        self.visible = PAGE;
        self.origin_select.update(cx, |select, cx| {
            select.set_selected_index(Some(IndexPath::default().row(0)), window, cx);
        });
        self.persist_prefs(cx);
        cx.notify();
    }

    pub(super) fn select_scope_coming_soon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.consoles_only = false;
        self.coming_soon_only = true;
        self.selected_origin = None;
        self.visible = PAGE;
        self.origin_select.update(cx, |select, cx| {
            select.set_selected_index(Some(IndexPath::default().row(0)), window, cx);
        });
        cx.notify();
    }

    pub(super) fn select_origin(
        &mut self,
        origin: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_pc = origin
            .as_deref()
            .is_some_and(|o| o.eq_ignore_ascii_case("pc"));
        if is_pc && self.consoles_only {
            self.consoles_only = false;
            self.persist_prefs(cx);
        }
        if is_pc {
            self.coming_soon_only = false;
        }
        self.selected_origin = origin.clone();
        self.visible = PAGE;
        let target = origin.as_deref().unwrap_or(ALL_ORIGINS_VALUE);
        let row = self
            .origin_counts
            .iter()
            .position(|(id, _, _)| id == target)
            .map(|i| i + 1)
            .unwrap_or(0);
        self.origin_select.update(cx, |select, cx| {
            select.set_selected_index(Some(IndexPath::default().row(row)), window, cx);
        });
        cx.notify();
    }

    pub(super) fn origin_label(&self, entry: &CatalogEntry) -> Option<String> {
        let id = entry.origin.as_deref()?.to_ascii_lowercase();
        Some(
            self.origin_names
                .get(&id)
                .cloned()
                .unwrap_or_else(|| id.to_ascii_uppercase()),
        )
    }

    pub(super) fn filtered_groups(&self) -> Vec<&DisplayGroup> {
        let source = if self.coming_soon_only {
            &self.soon_groups
        } else {
            &self.groups
        };
        let filter = FilterState {
            selected_origin: self.selected_origin.as_deref(),
            query: &self.query,
            sort: self.sort,
            native_only: !self.coming_soon_only && self.native_only,
            consoles_only: !self.coming_soon_only && self.consoles_only,
        };
        filter_and_sort(source, &self.origin_names, &filter)
    }

    /// Top featured console picks that are not already installed.
    pub(super) fn featured_groups(&self, snap: &StoreSnapshot) -> Vec<&DisplayGroup> {
        let mut ranked: Vec<&DisplayGroup> = self
            .groups
            .iter()
            .filter(|g| !snap.group_has_installed(g))
            .collect();
        ranked.sort_by(|a, b| {
            is_console_entry(&b.primary)
                .cmp(&is_console_entry(&a.primary))
                .then_with(|| b.primary.is_easy_setup().cmp(&a.primary.is_easy_setup()))
                .then_with(|| {
                    b.primary
                        .stars
                        .unwrap_or(0)
                        .cmp(&a.primary.stars.unwrap_or(0))
                })
                .then_with(|| a.title.cmp(&b.title))
        });
        ranked.into_iter().take(FEATURED_LIMIT).collect()
    }
}

/// Catalog section header with a subtle attribution link to RecompLauncher
/// when using the default catalog URL.
pub(super) fn render_catalog_header(total: usize, cx: &App) -> AnyElement {
    let url = irori_ui::models(cx)
        .settings
        .read(cx)
        .app
        .recomps_catalog_url
        .trim()
        .to_owned();
    let is_default =
        url.is_empty() || url.eq_ignore_ascii_case(irori_recomp_api::DEFAULT_CATALOG_URL);
    let credit = is_default.then(|| {
        Button::new("recomp-catalog-credit")
            .ghost()
            .xsmall()
            .rounded_full()
            .icon(IconName::ExternalLink)
            .label(t("manage.recomps.catalog_credit"))
            .on_click(|_, _, cx| cx.open_url("https://recomplauncher.com"))
    });
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_3()
        .child(irori_ui::components::SectionTitle::new(t_args(
            "manage.recomps.section.catalog",
            &[("count", &total.to_string())],
        )))
        .children(credit)
        .into_any_element()
}
