//! Primary pinned command bar, hub actions, discovery banner, and filter
//! helpers for [`RecompsSection`].

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, Size, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, SectionTitle};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::recomp::CatalogEntry;
use irori_ui::theme::UiColors;

use crate::common::{
    cap_btn, cap_btn_xs, cap_icon_btn, capsule_input, notify_success, row_between, segmented_pill,
    segmented_track, status_banner_card, tonal_pill_surface, wrapped_tooltip,
};

use std::rc::Rc;

use super::actions::DisplayGroup;
use super::folders::{add_recomp_sources, open_recomp_folders_dialog};
use super::import_dialog::open_external_import_dialog;
use super::query::{FilterState, ShowcaseKind, StoreSnapshot, filter_and_sort, is_console_entry};
use super::{FEATURED_DEFAULT_VISIBLE, FEATURED_LIMIT, PAGE, RecompsSection, recomp_store};

/// Monospace count pill embedded inside filter chips (toolbar & popovers).
pub(super) fn count_chip(count: usize, bg: Hsla, cx: &App) -> Div {
    div()
        .px_1p5()
        .rounded_full()
        .bg(bg)
        .font_family(cx.theme().mono_font_family.clone())
        .text_xs()
        .child(count.to_string())
}

impl RecompsSection {
    /// Trailing Row 1 hub controls (`Import` when detected, `ROM folders` pill + icon-only `Refresh`).
    pub(crate) fn render_hub_actions(entity: &Entity<Self>, cx: &App) -> Vec<AnyElement> {
        let state = entity.read(cx);
        let reloading = state.reloading;
        let external = state.external_recomps.clone();
        let weak = entity.downgrade();
        let mut actions = Vec::new();
        if !external.is_empty() {
            let weak_imp = weak.clone();
            let count = external.len();
            actions.push(
                cap_btn(
                    "recomp-import-btn",
                    CapsuleBtnVariant::Outline,
                    Some(IconName::Download),
                    t_args(
                        "manage.recomps.action.import_external",
                        &[("count", &count.to_string())],
                    ),
                    move |_, w, cx| {
                        let w_done = weak_imp.clone();
                        open_external_import_dialog(
                            external.clone(),
                            Rc::new(move |w, cx| {
                                if let Err(e) = w_done.update(cx, |this, cx| {
                                    this.schedule_copy_scan(w, cx);
                                }) {
                                    tracing::debug!("recomps section dropped before rescan: {e:#}");
                                }
                            }),
                            w,
                            cx,
                        );
                    },
                )
                .into_any_element(),
            );
        }
        actions.push(
            cap_btn(
                "recomp-folders-btn",
                CapsuleBtnVariant::Outline,
                Some(IconName::FolderOpen),
                t("manage.recomps.action.rom_folders"),
                |_, w, cx| open_recomp_folders_dialog(w, cx),
            )
            .into_any_element(),
        );
        actions.push(
            CapsuleBtn {
                compact: false,
                loading: reloading,
                ..cap_icon_btn(
                    "recomp-reload",
                    Size::Small,
                    IconName::RefreshCw,
                    t("manage.recomps.action.reload"),
                    move |_, w, cx| {
                        let _ = weak.update(cx, |this, cx| this.fetch_catalog(true, w, cx));
                    },
                )
            }
            .into_any_element(),
        );
        actions
    }

    /// Compact single-row pinned command bar sitting above the catalog list.
    pub(super) fn render_toolbar(
        &self,
        ready_count: usize,
        fav_count: usize,
        active_filters: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let search_icon = Icon::new(IconName::Search)
            .small()
            .text_color(c.muted)
            .into_any_element();

        let pc_selected = !self.coming_soon_only
            && self
                .selected_origin
                .as_deref()
                .is_some_and(|o| o.eq_ignore_ascii_case("pc"));
        let all_active =
            !self.coming_soon_only && !self.consoles_only && self.selected_origin.is_none();
        let consoles_active =
            !self.coming_soon_only && self.consoles_only && self.selected_origin.is_none();
        let soon_count = self.soon_groups.len();
        let show_in_library = ready_count > 0 || self.ready_only;
        let fav_tip = t("manage.recomps.filter.favorites");
        let chip_bg = |active: bool, tone: Hsla| {
            if active {
                tone.opacity(0.22)
            } else {
                c.fg.opacity(0.08)
            }
        };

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
                        segmented_pill("recomp-scope-all", all_active, c.primary, cx)
                            .debug_selector(|| "recomp-scope-all".to_string())
                            .child(t("manage.recomps.scope.all"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.select_scope(false, false, true, cx);
                            })),
                    )
                    .child(
                        segmented_pill("recomp-scope-consoles", consoles_active, c.primary, cx)
                            .debug_selector(|| "recomp-scope-consoles".to_string())
                            .child(Icon::new(IconName::Gamepad2).xsmall())
                            .child(t("manage.recomps.scope.consoles"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.select_scope(true, false, true, cx);
                            })),
                    )
                    .child(
                        segmented_pill("recomp-scope-pc", pc_selected, c.primary, cx)
                            .debug_selector(|| "recomp-scope-pc".to_string())
                            .child(Icon::new(IconName::Monitor).xsmall())
                            .child(t("manage.recomps.scope.pc"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.select_origin(Some("pc".to_string()), cx);
                            })),
                    )
                    .when(soon_count > 0, |track| {
                        track.child(
                            segmented_pill(
                                "recomp-scope-soon",
                                self.coming_soon_only,
                                c.warning,
                                cx,
                            )
                            .debug_selector(|| "recomp-scope-soon".to_string())
                            .child(Icon::new(IconName::Clock).xsmall())
                            .child(t_args(
                                "manage.recomps.scope.coming_soon",
                                &[("count", &soon_count.to_string())],
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.select_scope(false, true, false, cx);
                            })),
                        )
                    }),
            )
            .when(show_in_library, |row| {
                row.child(
                    tonal_pill_surface("recomp-filter-library", self.ready_only, c.success, cx)
                        .debug_selector(|| "recomp-filter-library".to_string())
                        .child(Icon::new(IconName::Check).xsmall().text_color(c.success_fg))
                        .child(t("manage.recomps.filter.in_library"))
                        .when(ready_count > 0, |pill| {
                            pill.child(count_chip(
                                ready_count,
                                chip_bg(self.ready_only, c.success),
                                cx,
                            ))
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
                let star_icon = if self.favorites_only || fav_count > 0 {
                    IconName::StarFill
                } else {
                    IconName::Star
                };
                tonal_pill_surface(
                    "recomp-filter-favorites",
                    self.favorites_only,
                    c.warning,
                    cx,
                )
                .debug_selector(|| "recomp-filter-favorites".to_string())
                .gap_1()
                .tooltip(move |w, cx| wrapped_tooltip(fav_tip.clone(), w, cx))
                .child(Icon::new(star_icon).xsmall().text_color(c.warn_fg))
                .when(fav_count > 0, |pill| {
                    pill.child(count_chip(
                        fav_count,
                        chip_bg(self.favorites_only, c.warning),
                        cx,
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.favorites_only = !this.favorites_only;
                    this.visible = PAGE;
                    cx.notify();
                }))
            })
            .child(self.render_filters_popover(cx))
            .when(active_filters, |row| {
                row.child(CapsuleBtn {
                    debug_id: Some("recomp-clear-filters-bar".into()),
                    ..cap_icon_btn(
                        "recomp-clear-filters-bar",
                        Size::XSmall,
                        IconName::RotateCcw,
                        t("manage.recomps.action.clear_filters"),
                        cx.listener(|this, _, w, cx| this.clear_filters(w, cx)),
                    )
                })
            });

        row_between()
            .debug_selector(|| "recomp-command-bar".to_string())
            .flex_shrink_0()
            .flex_wrap()
            .gap_2()
            .child(left)
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1p5()
                    .child(self.render_sort_popover(cx))
                    .child(self.render_layout_popover(cx)),
            )
            .into_any_element()
    }

    /// Non-blocking banner when one catalog feed failed while the other loaded.
    pub(super) fn render_catalog_warnings_banner(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let first = self.catalog_warnings.first()?;
        let c = UiColors::of(cx);
        let msg = t_args(
            "manage.recomps.warning.partial_feed",
            &[("source", first.source.label()), ("error", &first.message)],
        );
        Some(status_banner_card(
            "recomp-catalog-warning-banner",
            IconName::TriangleAlert,
            c.warning,
            None,
            msg,
            None,
            cx,
        ))
    }

    /// 1-click banner offering to import recomps installed by RecompLauncher or Quiver Launcher.
    pub(super) fn render_external_import_banner(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.external_banner_dismissed {
            return None;
        }
        let offered: Vec<_> = self
            .external_recomps
            .iter()
            .filter(|e| !e.dismissed)
            .cloned()
            .collect();
        if offered.is_empty() {
            return None;
        }
        let c = UiColors::of(cx);
        let count = offered.len();
        let has_rl = offered
            .iter()
            .any(|e| e.launcher == irori_ui::store_ports::recomp::CatalogSource::RecompLauncher);
        let has_q = offered
            .iter()
            .any(|e| e.launcher == irori_ui::store_ports::recomp::CatalogSource::Quiver);
        let launchers = match (has_rl, has_q) {
            (true, true) => "RecompLauncher & Quiver",
            (true, false) => "RecompLauncher",
            _ => "Quiver",
        };
        let msg = if count == 1 {
            t_args(
                "manage.recomps.import.banner_one",
                &[("launcher", launchers)],
            )
        } else {
            t_args(
                "manage.recomps.import.banner_other",
                &[("count", &count.to_string()), ("launcher", launchers)],
            )
        };
        let all_items = self.external_recomps.clone();
        let dismiss_keys: Vec<String> = offered.iter().map(|e| e.key.clone()).collect();
        let weak = cx.entity().downgrade();
        let trailing = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1p5()
            .child(cap_btn_xs(
                "recomp-ext-banner-import",
                CapsuleBtnVariant::Primary,
                Some(IconName::Download),
                t("manage.recomps.import.banner_cta"),
                move |_, window, cx| {
                    let w_done = weak.clone();
                    open_external_import_dialog(
                        all_items.clone(),
                        Rc::new(move |w, cx| {
                            if let Err(e) = w_done.update(cx, |this, cx| {
                                this.schedule_copy_scan(w, cx);
                            }) {
                                tracing::debug!("recomps section dropped before rescan: {e:#}");
                            }
                        }),
                        window,
                        cx,
                    );
                },
            ))
            .child(cap_icon_btn(
                "recomp-ext-banner-dismiss",
                Size::XSmall,
                IconName::X,
                t("manage.recomps.banner.dismiss"),
                cx.listener(move |this, _, _, cx| {
                    this.external_banner_dismissed = true;
                    for item in &mut this.external_recomps {
                        if dismiss_keys.contains(&item.key) {
                            item.dismissed = true;
                        }
                    }
                    if let Some(store) = recomp_store(cx) {
                        let keys = dismiss_keys.clone();
                        irori_ui::run(cx, async move {
                            if let Err(e) = store.dismiss_external_recomps(keys).await {
                                tracing::warn!("dismissing external recomps: {e:#}");
                            }
                            Ok(())
                        })
                        .detach();
                    }
                    cx.notify();
                }),
            ))
            .into_any_element();

        Some(status_banner_card(
            "recomp-external-import-banner",
            IconName::FolderOpen,
            c.info,
            None,
            msg,
            Some(trailing),
            cx,
        ))
    }

    /// 1-click multi-disk ROM discovery banner.
    pub(super) fn render_discovered_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.banner_dismissed || self.discovered_rom_folders.is_empty() {
            return None;
        }
        let c = UiColors::of(cx);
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
        let trailing = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1p5()
            .child(cap_btn_xs(
                "recomp-banner-link",
                CapsuleBtnVariant::Primary,
                Some(IconName::Link),
                t("manage.recomps.banner.link_cta"),
                cx.listener(move |this, _, window, cx| {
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
                }),
            ))
            .child(cap_icon_btn(
                "recomp-banner-dismiss",
                Size::XSmall,
                IconName::X,
                t("manage.recomps.banner.dismiss"),
                cx.listener(|this, _, _, cx| {
                    this.banner_dismissed = true;
                    cx.notify();
                }),
            ))
            .into_any_element();

        Some(status_banner_card(
            "recomp-discovered-banner",
            IconName::FolderSearch,
            c.primary,
            None,
            msg,
            Some(trailing),
            cx,
        ))
    }

    /// Top showcase heading ("Ready in your library" or "Popular") with expand toggle.
    pub(super) fn render_featured_header(
        &self,
        kind: ShowcaseKind,
        featured_total: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let (dot_color, heading) = match kind {
            ShowcaseKind::Compatible => (
                c.success,
                t_args(
                    "manage.recomps.section.compatible",
                    &[("count", &featured_total.to_string())],
                ),
            ),
            ShowcaseKind::Popular => (c.primary, t("manage.recomps.section.popular")),
        };
        let toggle_label = if self.featured_expanded {
            t("manage.recomps.featured.show_less")
        } else {
            t_args(
                "manage.recomps.featured.show_all",
                &[("count", &featured_total.to_string())],
            )
        };
        row_between()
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
            .when(featured_total > FEATURED_DEFAULT_VISIBLE, |row| {
                row.child(CapsuleBtn {
                    debug_id: Some("recomp-featured-toggle".into()),
                    ..cap_btn_xs(
                        "recomp-featured-toggle",
                        CapsuleBtnVariant::Ghost,
                        None,
                        toggle_label,
                        cx.listener(|this, _, _, cx| {
                            this.featured_expanded = !this.featured_expanded;
                            cx.notify();
                        }),
                    )
                })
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

    fn select_scope(
        &mut self,
        consoles_only: bool,
        coming_soon_only: bool,
        persist: bool,
        cx: &mut Context<Self>,
    ) {
        self.consoles_only = consoles_only;
        self.coming_soon_only = coming_soon_only;
        if coming_soon_only {
            self.ready_only = false;
        }
        self.selected_origin = None;
        self.visible = PAGE;
        if persist {
            self.persist_prefs(cx);
        }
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

    /// Top showcase picks: library-compatible uninstalled ports, or popular console highlights.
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

/// Catalog section header with subtle attribution links to RecompLauncher and Quiver.
pub(super) fn render_catalog_header(total: usize, cx: &App) -> AnyElement {
    let url = irori_ui::models(cx)
        .settings
        .read(cx)
        .app
        .recomps_catalog_url
        .trim()
        .to_owned();
    let is_default = url.is_empty()
        || url.eq_ignore_ascii_case(irori_ui::store_ports::recomp::DEFAULT_CATALOG_URL);
    let credits = is_default.then(|| {
        h_flex()
            .items_center()
            .gap_1()
            .child(cap_btn_xs(
                "recomp-catalog-credit",
                CapsuleBtnVariant::Ghost,
                Some(IconName::ExternalLink),
                t("manage.recomps.catalog_credit"),
                |_, _, cx| cx.open_url("https://recomplauncher.com"),
            ))
            .child(cap_btn_xs(
                "recomp-quiver-credit",
                CapsuleBtnVariant::Ghost,
                Some(IconName::ExternalLink),
                t("manage.recomps.quiver_credit"),
                |_, _, cx| cx.open_url("https://quiverlauncher.com"),
            ))
    });
    row_between()
        .gap_3()
        .child(SectionTitle::new(t_args(
            "manage.recomps.section.catalog",
            &[("count", &total.to_string())],
        )))
        .children(credits)
        .into_any_element()
}
