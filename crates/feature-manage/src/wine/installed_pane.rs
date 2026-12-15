//! Actionable `Installed` pane inside the Wine & Proton manager's `Builds` tab:
//! progressive-disclosure origin filters and local search, watched custom
//! folders, flat hairline-divided Irori-managed rows (with consolidated
//! `N in Steam` header pill, inline `Update` / `Rollback`, and overflow menu),
//! and collapsible system-detected origin groups.

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::{Event, WineInstallation};
use irori_runtime::manager::{Release, ReleaseKind};
use irori_ui::components::{EmptyState, StoreLogo};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::{hairline_color, hover_wash};

use super::installed::{OriginBuckets, OriginFilter, WineOrigin, origin_buckets, shorten_home};
use super::ui::{
    PaneSpec, PillTone, choice_pill, eid, flat_list_row, inset_fill, muted_color, muted_xs,
    pane_shell, pill_with_icon, section_bar, wine_capsule_input,
};
use super::{SystemState, WineManagerView, pinned_games_for_release};
use crate::common::{backend_op, plain_tooltip};
use crate::format;

const SEARCH_AUTO_SHOW_THRESHOLD: usize = 6;

impl WineManagerView {
    fn origin_pill(
        &self,
        id: &'static str,
        label: SharedString,
        active: OriginFilter,
        val: OriginFilter,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        choice_pill(
            id,
            label,
            active == val,
            cx,
            cx.listener(move |this, _, _, cx| {
                if this.origin_filter != val {
                    this.origin_filter = val;
                    cx.notify();
                }
            }),
        )
        .debug_selector(move || id.into())
    }

    fn installed_buckets(&self) -> (usize, OriginBuckets) {
        let Some(SystemState::Loaded {
            managed, detected, ..
        }) = &self.system
        else {
            return (0, OriginBuckets::default());
        };
        let det_count: usize = detected.iter().map(|(_, l)| l.len()).sum();
        (managed.len() + det_count, origin_buckets(managed, detected))
    }

    pub(super) fn render_installed_pane(
        &self,
        inner_scroll: bool,
        recessed: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (bg, mono, hairline, muted) = (
            cx.theme().background,
            cx.theme().mono_font_family.clone(),
            hairline_color(cx),
            muted_color(cx),
        );
        let app = models(cx).settings.read(cx).app.clone();
        let (total_builds, buckets) = self.installed_buckets();
        let active_filter = buckets.sanitize(self.origin_filter);
        let query = self.installed_search.read(cx).value().trim().to_string();
        let show_origin_pills = buckets.distinct_count() >= 2;
        let show_search_toggle = total_builds > 0 && total_builds < SEARCH_AUTO_SHOW_THRESHOLD;
        let search_toggled_open = self.installed_search_open || !query.is_empty();
        let inline_search_takeover = show_search_toggle && search_toggled_open;
        let auto_show_search = total_builds >= SEARCH_AUTO_SHOW_THRESHOLD;
        let disk_summary = format::size(self.managed_disk_bytes());

        let count_label = |label: SharedString, count: usize| -> SharedString {
            if count > 0 {
                format!("{label} ({count})").into()
            } else {
                label
            }
        };

        let filters = show_origin_pills.then(|| {
            h_flex()
                .gap_1()
                .flex_wrap()
                .flex_1()
                .min_w_0()
                .child(self.origin_pill(
                    "wine-origin-all",
                    count_label(t("manage.wine.installed.filter.all"), total_builds),
                    active_filter,
                    OriginFilter::All,
                    cx,
                ))
                .when(buckets.has_irori, |r| {
                    r.child(self.origin_pill(
                        "wine-origin-irori",
                        count_label(t("manage.wine.installed.filter.irori"), buckets.irori_count),
                        active_filter,
                        OriginFilter::Irori,
                        cx,
                    ))
                })
                .when(buckets.has_steam, |r| {
                    r.child(self.origin_pill(
                        "wine-origin-steam",
                        count_label(t("manage.wine.installed.filter.steam"), buckets.steam_count),
                        active_filter,
                        OriginFilter::Steam,
                        cx,
                    ))
                })
                .when(buckets.has_other, |r| {
                    r.child(self.origin_pill(
                        "wine-origin-other",
                        count_label(t("manage.wine.installed.filter.other"), buckets.other_count),
                        active_filter,
                        OriginFilter::Other,
                        cx,
                    ))
                })
        });

        let top_row = if inline_search_takeover {
            h_flex()
                .w_full()
                .gap_1p5()
                .items_center()
                .child(
                    div()
                        .debug_selector(|| "wine-installed-search-box".into())
                        .flex_1()
                        .min_w_0()
                        .child(wine_capsule_input(
                            &self.installed_search,
                            true,
                            true,
                            false,
                            window,
                            cx,
                        )),
                )
                .child(
                    Button::new("toggle-installed-search")
                        .debug_selector(|| "toggle-installed-search".into())
                        .ghost()
                        .small()
                        .rounded_full()
                        .icon(IconName::X)
                        .tooltip(t("manage.wine.installed.search_tooltip"))
                        .accessibility_label(t("manage.wine.installed.search_tooltip"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.installed_search_open = false;
                            this.installed_search
                                .update(cx, |s, cx| s.set_value("", window, cx));
                            cx.notify();
                        })),
                )
        } else {
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .justify_between()
                .child(
                    h_flex()
                        .min_w_0()
                        .gap_1p5()
                        .items_center()
                        .child(Icon::new(IconName::HardDrive).xsmall().text_color(muted))
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .truncate()
                                .child(t("manage.wine.pane.installed")),
                        )
                        .when_some(disk_summary, |row, size| {
                            row.child(
                                muted_xs(format!("· {size}"), cx)
                                    .font_semibold()
                                    .flex_shrink_0(),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .flex_shrink_0()
                        .when(show_search_toggle, |row| {
                            row.child(
                                Button::new("toggle-installed-search")
                                    .debug_selector(|| "toggle-installed-search".into())
                                    .ghost()
                                    .small()
                                    .rounded_full()
                                    .icon(IconName::Search)
                                    .tooltip(t("manage.wine.installed.search_tooltip"))
                                    .accessibility_label(t("manage.wine.installed.search_tooltip"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.installed_search_open = true;
                                        this.installed_search
                                            .update(cx, |s, cx| s.focus(window, cx));
                                        cx.notify();
                                    })),
                            )
                        })
                        .child(
                            Button::new("add-path")
                                .outline()
                                .small()
                                .rounded_full()
                                .icon(IconName::FolderPlus)
                                .label(t("manage.wine.custom.add"))
                                .on_click(
                                    cx.listener(|this, _, w, cx| this.add_custom_path(w, cx)),
                                ),
                        ),
                )
        };

        let header = v_flex()
            .child(top_row)
            .when(show_origin_pills || auto_show_search, |col| {
                col.child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .children(filters)
                        .when(auto_show_search, |row| {
                            row.child(
                                div()
                                    .debug_selector(|| "wine-installed-search-box".into())
                                    .w(if show_origin_pills {
                                        rems(9.5)
                                    } else {
                                        rems(13.)
                                    })
                                    .flex_shrink_0()
                                    .child(wine_capsule_input(
                                        &self.installed_search,
                                        true,
                                        true,
                                        false,
                                        window,
                                        cx,
                                    )),
                            )
                        }),
                )
            })
            .when(!app.custom_wine_paths.is_empty(), |col| {
                col.child(
                    h_flex()
                        .gap_1p5()
                        .flex_wrap()
                        .items_center()
                        .child(muted_xs(
                            format!("{}:", t("manage.wine.custom.watched")),
                            cx,
                        ))
                        .children(app.custom_wine_paths.iter().enumerate().map(|(ix, p)| {
                            let (remove, full) = (p.clone(), SharedString::from(p.clone()));
                            h_flex()
                                .id(eid("custom-chip", ix))
                                .gap_1()
                                .pl_2()
                                .pr_1()
                                .py_0p5()
                                .rounded_full()
                                .bg(bg)
                                .border_1()
                                .border_color(hairline)
                                .items_center()
                                .tooltip(move |w, cx| plain_tooltip(full.clone(), w, cx))
                                .child(
                                    muted_xs(shorten_home(p), cx)
                                        .font_family(mono.clone())
                                        .max_w(rems(13.)),
                                )
                                .child(
                                    Button::new(eid("remove-custom", ix))
                                        .ghost()
                                        .xsmall()
                                        .compact()
                                        .rounded_full()
                                        .icon(IconName::X)
                                        .tooltip(t("manage.wine.custom.remove"))
                                        .on_click(move |_, _, cx| {
                                            let remove = remove.clone();
                                            backend_op(cx, move |b| {
                                                b.settings.update_app(|s| {
                                                    s.custom_wine_paths.retain(|x| x != &remove)
                                                });
                                                b.bus.emit(Event::WineVersionsChanged);
                                            });
                                        }),
                                )
                        })),
                )
            });

        pane_shell(
            PaneSpec {
                id: "wine-installed-pane",
                scroll: "wine-installed-scroll",
                inner_scroll,
                recessed,
            },
            header,
            None,
            self.render_installed_body(&app, active_filter, cx),
            cx,
        )
    }

    fn render_installed_body(
        &self,
        app: &irori_core::AppSettings,
        active_filter: OriginFilter,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = muted_color(cx);
        let default_bin = app.game.wine_version.bin.as_str();
        let share_steam = cfg!(target_os = "linux") && app.download_proton_to_steam;
        let previous: Vec<String> = models(cx)
            .components
            .read(cx)
            .report
            .previous
            .iter()
            .map(|p| p.version.clone())
            .collect();
        let query = self.installed_search.read(cx).value().trim().to_lowercase();

        let Some(SystemState::Loaded {
            managed,
            detected,
            pinned_games,
            ..
        }) = &self.system
        else {
            return h_flex()
                .p_4()
                .gap_2()
                .text_sm()
                .text_color(muted)
                .child(Spinner::new().small())
                .child(t("manage.wine.system.loading"))
                .into_any_element();
        };
        if managed.is_empty() && detected.is_empty() && previous.is_empty() {
            return div()
                .p_4()
                .child(
                    EmptyState::new(IconName::Wine, t("manage.wine.system.empty.title"))
                        .description(t("manage.wine.system.empty.description")),
                )
                .into_any_element();
        }
        let f_managed: Vec<&Release> = if active_filter.includes_managed() {
            managed
                .iter()
                .filter(|r| {
                    query.is_empty()
                        || r.version.to_lowercase().contains(&query)
                        || r.kind.to_lowercase().contains(&query)
                        || r.install_dir
                            .as_deref()
                            .is_some_and(|dir| dir.to_lowercase().contains(&query))
                })
                .collect()
        } else {
            Vec::new()
        };
        let seen_ver: HashSet<&str> = f_managed.iter().map(|r| r.version.as_str()).collect();
        let orphans: Vec<String> = if active_filter.includes_managed() {
            previous
                .iter()
                .filter(|p| {
                    !seen_ver.contains(p.as_str())
                        && (query.is_empty() || p.to_lowercase().contains(&query))
                })
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let f_detected: Vec<(WineOrigin, Vec<&WineInstallation>)> = detected
            .iter()
            .filter(|(o, _)| active_filter.matches_detected(*o))
            .filter_map(|(o, list)| {
                let items: Vec<&WineInstallation> = list
                    .iter()
                    .filter(|w| {
                        query.is_empty()
                            || w.name.to_lowercase().contains(&query)
                            || w.bin.to_lowercase().contains(&query)
                            || o.label().to_lowercase().contains(&query)
                    })
                    .collect();
                (!items.is_empty()).then_some((*o, items))
            })
            .collect();

        if f_managed.is_empty() && f_detected.is_empty() && orphans.is_empty() {
            return div()
                .p_6()
                .text_sm()
                .text_color(muted)
                .child(t("manage.wine.installed.no_match"))
                .into_any_element();
        }

        let mut col = v_flex().w_full();
        let mut has_section = false;

        if !f_managed.is_empty() {
            let linked_in_view = if share_steam {
                f_managed
                    .iter()
                    .filter(|r| r.release_kind().is_some_and(ReleaseKind::is_proton))
                    .count()
            } else {
                0
            };
            let steam_pill = (linked_in_view > 0).then(|| {
                pill_with_icon(
                    StoreLogo::Steam.icon().into_any_element(),
                    t_args(
                        "manage.wine.installed.in_steam_count",
                        &[("count", &linked_in_view.to_string())],
                    ),
                    PillTone::Info,
                    cx,
                )
                .into_any_element()
            });
            col = col.child(section_bar(
                t("manage.wine.installed.section_managed"),
                f_managed.len(),
                steam_pill,
                !has_section,
                cx,
            ));
            has_section = true;
            for (ix, r) in f_managed.iter().enumerate() {
                let has_rb = previous.iter().any(|p| p == &r.version);
                let pinned = pinned_games_for_release(r, pinned_games);
                col =
                    col.child(self.render_managed_row(r, default_bin, has_rb, pinned, ix == 0, cx));
            }
        }

        if !orphans.is_empty() {
            col = col.child(section_bar(
                t("manage.updates.section.previous"),
                orphans.len(),
                None,
                !has_section,
                cx,
            ));
            has_section = true;
            for (ix, ver) in orphans.into_iter().enumerate() {
                let (target, sel) = (ver.clone(), ver.clone());
                col = col.child(
                    flat_list_row(false, ix == 0, cx)
                        .debug_selector(move || format!("rollback-{sel}"))
                        .child(
                            h_flex()
                                .w_full()
                                .gap_3()
                                .items_center()
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .truncate()
                                                .child(ver.clone()),
                                        )
                                        .child(muted_xs(t("manage.updates.previous_detail"), cx)),
                                )
                                .child(
                                    Button::new(eid("go-back", &ver))
                                        .small()
                                        .outline()
                                        .rounded_full()
                                        .icon(IconName::Undo2)
                                        .label(t("manage.updates.go_back"))
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.confirm_rollback(target.clone(), None, w, cx)
                                        })),
                                ),
                        ),
                );
            }
        }

        if !f_detected.is_empty() {
            let total: usize = f_detected.iter().map(|(_, l)| l.len()).sum();
            col = col.child(section_bar(
                t("manage.wine.installed.section_detected"),
                total,
                None,
                !has_section,
                cx,
            ));
            for (gix, (o, list)) in f_detected.into_iter().enumerate() {
                col = col.child(self.render_origin_group(
                    o,
                    list,
                    default_bin,
                    query.is_empty(),
                    gix == 0,
                    cx,
                ));
            }
        }
        col.into_any_element()
    }

    fn render_origin_group(
        &self,
        origin: WineOrigin,
        list: Vec<&WineInstallation>,
        default_bin: &str,
        can_collapse: bool,
        first_group: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pinned_games = match &self.system {
            Some(SystemState::Loaded { pinned_games, .. }) => Some(pinned_games),
            _ => None,
        };
        let (muted, fg, hairline, hover) = (
            muted_color(cx),
            cx.theme().foreground,
            hairline_color(cx),
            hover_wash(cx),
        );
        let collapsed = can_collapse && self.collapsed_origins.contains(&origin);
        let icon = match origin {
            WineOrigin::Steam => StoreLogo::Steam.icon().text_color(muted),
            WineOrigin::Lutris => StoreLogo::Lutris.icon().text_color(muted),
            WineOrigin::Custom => Icon::new(IconName::Folder).xsmall().text_color(muted),
            WineOrigin::System => Icon::new(IconName::HardDrive).xsmall().text_color(muted),
            WineOrigin::Irori | WineOrigin::Bottles | WineOrigin::Other => {
                Icon::new(IconName::Wine).xsmall().text_color(muted)
            }
        };
        let chev = if collapsed {
            IconName::ChevronRight
        } else {
            IconName::ChevronDown
        };
        let mut grp = v_flex().w_full().child(
            h_flex()
                .id(eid("origin-group", format!("{origin:?}")))
                .keyboard_focusable(cx)
                .w_full()
                .px_3p5()
                .py_1p5()
                .gap_2()
                .items_center()
                .bg(inset_fill(cx))
                .when(!first_group, |r| r.border_t_1().border_color(hairline))
                .when(!collapsed, |r| r.border_b_1().border_color(hairline))
                .cursor_pointer()
                .text_color(muted)
                .hover(move |s| s.bg(hover).text_color(fg))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.collapsed_origins.remove(&origin) {
                        this.collapsed_origins.insert(origin);
                    }
                    cx.notify();
                }))
                .child(Icon::new(chev).xsmall().text_color(muted))
                .child(icon)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .font_semibold()
                        .truncate()
                        .child(origin.label()),
                )
                .child(muted_xs(list.len().to_string(), cx).font_semibold()),
        );
        if !collapsed {
            for (ix, w) in list.into_iter().enumerate() {
                let pinned = pinned_games
                    .and_then(|map| map.get(&w.bin))
                    .cloned()
                    .unwrap_or_default();
                grp = grp.child(self.render_detected_row(
                    origin,
                    ix,
                    w,
                    default_bin,
                    pinned,
                    ix == 0,
                    cx,
                ));
            }
        }
        grp.into_any_element()
    }
}
