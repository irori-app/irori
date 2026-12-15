//! Primary pinned command bar, hub actions, discovery banner, and filter
//! helpers for [`RecompsSection`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_recomp_api::CatalogEntry;
use irori_ui::components::SectionTitle;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::icon_halo;

use crate::common::{
    capsule_input, notify_success, segmented_pill, segmented_track, tonal_pill_surface,
    wrapped_tooltip,
};

use super::actions::DisplayGroup;
use super::folders::{add_recomp_sources, open_recomp_folders_dialog};
use super::query::{FilterState, ShowcaseKind, StoreSnapshot, filter_and_sort, is_console_entry};
use super::{FEATURED_DEFAULT_VISIBLE, FEATURED_LIMIT, PAGE, RecompsSection};

impl RecompsSection {
    /// Trailing Row 1 hub controls (`ROM folders` pill + icon-only `Refresh`).
    pub(crate) fn render_hub_actions(entity: &Entity<Self>, cx: &App) -> Vec<AnyElement> {
        let reloading = entity.read(cx).reloading;
        let reload_tip = t("manage.recomps.action.reload");
        let weak = entity.downgrade();

        vec![
            Button::new("recomp-folders-btn")
                .outline()
                .small()
                .rounded_full()
                .icon(IconName::FolderOpen)
                .label(t("manage.recomps.action.rom_folders"))
                .on_click(|_, window, cx| {
                    open_recomp_folders_dialog(window, cx);
                })
                .into_any_element(),
            Button::new("recomp-reload")
                .ghost()
                .small()
                .rounded_full()
                .icon(IconName::RefreshCw)
                .loading(reloading)
                .tooltip(reload_tip.clone())
                .accessibility_label(reload_tip)
                .on_click(move |_, window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.fetch_catalog(true, window, cx);
                    });
                })
                .into_any_element(),
        ]
    }

    /// Compact single-row pinned command bar sitting above the catalog list:
    /// `Search games` capsule, segmented scope rail, tonal `In library` and
    /// compact `★` favorite chips, unified `Filters` popover, semantic-icon
    /// `Sort` popover, and 3-card `Layout` wireframe popover.
    pub(super) fn render_toolbar(
        &self,
        ready_count: usize,
        fav_count: usize,
        active_filters: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (fg, muted, primary, success, warning, mono) = {
            let theme = cx.theme();
            (
                theme.foreground,
                theme.muted_foreground,
                theme.primary,
                theme.success,
                theme.warning,
                theme.mono_font_family.clone(),
            )
        };
        let success_ink = legible(
            success,
            &[cx.theme().secondary, cx.theme().background],
            TEXT_CONTRAST,
            cx,
        );
        let warning_ink = legible(
            warning,
            &[cx.theme().secondary, cx.theme().background],
            TEXT_CONTRAST,
            cx,
        );
        let search_icon = Icon::new(IconName::Search)
            .small()
            .text_color(muted)
            .into_any_element();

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
        let show_in_library = ready_count > 0 || self.ready_only;
        let fav_tip = t("manage.recomps.filter.favorites");
        let clear_tip = t("manage.recomps.action.clear_filters");

        let left = h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(div().w(rems(11.0)).flex_shrink_0().child(capsule_input(
                &self.search_input,
                Some(search_icon),
                true,
                true,
                window,
                cx,
            )))
            .child(
                segmented_track(cx)
                    .id("recomp-scope")
                    .child(
                        segmented_pill("recomp-scope-all", all_scope_active, primary, cx)
                            .debug_selector(|| "recomp-scope-all".to_string())
                            .child(t("manage.recomps.scope.all"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.select_scope_all(cx);
                            })),
                    )
                    .child(
                        segmented_pill("recomp-scope-consoles", consoles_scope_active, primary, cx)
                            .debug_selector(|| "recomp-scope-consoles".to_string())
                            .child(Icon::new(IconName::Gamepad2).xsmall())
                            .child(t("manage.recomps.scope.consoles"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.select_scope_consoles(cx);
                            })),
                    )
                    .child(
                        segmented_pill("recomp-scope-pc", pc_selected, primary, cx)
                            .debug_selector(|| "recomp-scope-pc".to_string())
                            .child(Icon::new(IconName::Monitor).xsmall())
                            .child(t("manage.recomps.scope.pc"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.select_origin(Some("pc".to_string()), cx);
                            })),
                    )
                    .when(soon_count > 0, |track| {
                        track.child(
                            segmented_pill("recomp-scope-soon", self.coming_soon_only, warning, cx)
                                .debug_selector(|| "recomp-scope-soon".to_string())
                                .child(Icon::new(IconName::Clock).xsmall())
                                .child(soon_label)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.select_scope_coming_soon(cx);
                                })),
                        )
                    }),
            )
            .when(show_in_library, |row| {
                let count_bg = if self.ready_only {
                    success.opacity(0.22)
                } else {
                    fg.opacity(0.08)
                };
                row.child(
                    tonal_pill_surface("recomp-filter-library", self.ready_only, success, cx)
                        .debug_selector(|| "recomp-filter-library".to_string())
                        .px_2p5()
                        .py_1()
                        .gap_1p5()
                        .child(Icon::new(IconName::Check).xsmall().text_color(success_ink))
                        .child(t("manage.recomps.filter.in_library"))
                        .when(ready_count > 0, |pill| {
                            pill.child(
                                div()
                                    .px_1p5()
                                    .rounded_full()
                                    .bg(count_bg)
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .child(ready_count.to_string()),
                            )
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ready_only = !this.ready_only;
                            if this.ready_only {
                                this.coming_soon_only = false;
                            }
                            this.visible = PAGE;
                            cx.notify();
                        })),
                )
            })
            .child({
                let count_bg = if self.favorites_only {
                    warning.opacity(0.22)
                } else {
                    fg.opacity(0.08)
                };
                let star_icon = if self.favorites_only || fav_count > 0 {
                    IconName::StarFill
                } else {
                    IconName::Star
                };
                tonal_pill_surface("recomp-filter-favorites", self.favorites_only, warning, cx)
                    .debug_selector(|| "recomp-filter-favorites".to_string())
                    .px_2p5()
                    .py_1()
                    .gap_1()
                    .tooltip(move |w, cx| wrapped_tooltip(fav_tip.clone(), w, cx))
                    .child(Icon::new(star_icon).xsmall().text_color(warning_ink))
                    .when(fav_count > 0, |pill| {
                        pill.child(
                            div()
                                .px_1p5()
                                .rounded_full()
                                .bg(count_bg)
                                .font_family(mono)
                                .text_xs()
                                .child(fav_count.to_string()),
                        )
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.favorites_only = !this.favorites_only;
                        this.visible = PAGE;
                        cx.notify();
                    }))
            })
            .child(self.render_filters_popover(cx))
            .when(active_filters, |row| {
                row.child(
                    Button::new("recomp-clear-filters-bar")
                        .debug_selector(|| "recomp-clear-filters-bar".to_string())
                        .ghost()
                        .xsmall()
                        .compact()
                        .rounded_full()
                        .icon(IconName::RotateCcw)
                        .tooltip(clear_tip.clone())
                        .accessibility_label(clear_tip)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.clear_filters(window, cx);
                        })),
                )
            });

        let right = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1p5()
            .child(self.render_sort_popover(cx))
            .child(self.render_layout_popover(cx));

        h_flex()
            .debug_selector(|| "recomp-command-bar".to_string())
            .w_full()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(left)
            .child(right)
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
        let dismiss_tip = t("manage.recomps.banner.dismiss");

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
                                .tooltip(dismiss_tip.clone())
                                .accessibility_label(dismiss_tip)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.banner_dismissed = true;
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element(),
        )
    }

    /// Top showcase heading ("Ready in your library" when local copies are
    /// detected, falling back to "Popular") with optional expand/collapse toggle.
    pub(super) fn render_featured_header(
        &self,
        kind: ShowcaseKind,
        featured_total: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (primary, success) = {
            let theme = cx.theme();
            (theme.primary, theme.success)
        };
        let dot_color = match kind {
            ShowcaseKind::Compatible => success,
            ShowcaseKind::Popular => primary,
        };
        let heading = match kind {
            ShowcaseKind::Compatible => t_args(
                "manage.recomps.section.compatible",
                &[("count", &featured_total.to_string())],
            ),
            ShowcaseKind::Popular => t("manage.recomps.section.popular"),
        };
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
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(rems(0.45))
                            .h(rems(0.45))
                            .rounded_full()
                            .bg(dot_color),
                    )
                    .child(SectionTitle::new(heading)),
            )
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
            || self.ready_only
            || self.favorites_only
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
        self.ready_only = false;
        self.favorites_only = false;
        self.consoles_only = false;
        self.coming_soon_only = false;
        self.visible = PAGE;
        self.persist_prefs(cx);
        cx.notify();
    }

    pub(super) fn select_scope_all(&mut self, cx: &mut Context<Self>) {
        self.consoles_only = false;
        self.coming_soon_only = false;
        self.selected_origin = None;
        self.visible = PAGE;
        self.persist_prefs(cx);
        cx.notify();
    }

    pub(super) fn select_scope_consoles(&mut self, cx: &mut Context<Self>) {
        self.consoles_only = true;
        self.coming_soon_only = false;
        self.selected_origin = None;
        self.visible = PAGE;
        self.persist_prefs(cx);
        cx.notify();
    }

    pub(super) fn select_scope_coming_soon(&mut self, cx: &mut Context<Self>) {
        self.consoles_only = false;
        self.coming_soon_only = true;
        self.ready_only = false;
        self.selected_origin = None;
        self.visible = PAGE;
        cx.notify();
    }

    pub(super) fn select_origin(&mut self, origin: Option<String>, cx: &mut Context<Self>) {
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
        self.selected_origin = origin;
        self.visible = PAGE;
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

    pub(super) fn filtered_groups(&self, snap: &StoreSnapshot) -> Vec<&DisplayGroup> {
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
        let mut out = filter_and_sort(source, &self.origin_names, &filter);
        if self.ready_only && !self.coming_soon_only {
            out.retain(|g| snap.group_has_copy(g));
        }
        if self.favorites_only {
            out.retain(|g| snap.group_is_favorite(g));
        }
        out
    }

    /// Top showcase picks: library-compatible uninstalled ports when at least
    /// one local copy (ROM/ISO or installed PC store game) is detected,
    /// otherwise falling back to popular console highlights.
    pub(super) fn showcase_groups(
        &self,
        snap: &StoreSnapshot,
    ) -> (ShowcaseKind, Vec<&DisplayGroup>) {
        let mut compatible: Vec<&DisplayGroup> = self
            .groups
            .iter()
            .filter(|g| !snap.group_has_installed(g) && snap.group_has_copy(g))
            .collect();
        if !compatible.is_empty() {
            compatible.sort_by(|a, b| {
                b.primary
                    .stars
                    .unwrap_or(0)
                    .cmp(&a.primary.stars.unwrap_or(0))
                    .then_with(|| a.title.cmp(&b.title))
            });
            compatible.truncate(12);
            return (ShowcaseKind::Compatible, compatible);
        }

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
        (
            ShowcaseKind::Popular,
            ranked.into_iter().take(FEATURED_LIMIT).collect(),
        )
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
        .child(SectionTitle::new(t_args(
            "manage.recomps.section.catalog",
            &[("count", &total.to_string())],
        )))
        .children(credit)
        .into_any_element()
}
