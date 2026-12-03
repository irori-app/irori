//! Primary toolbar and quick-filter strip renderers for [`RecompsSection`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonGroup, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::select::Select;
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _, StyledExt as _, h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_core::HostPlatform;
use irori_ui::components::SectionTitle;
use irori_ui::i18n::{t, t_args};

use crate::common::notify_success;

use super::folders::{add_recomp_sources, open_recomp_folders_dialog};
use super::{FEATURED_DEFAULT_VISIBLE, PAGE, QUICK_ORIGIN_LIMIT, RecompsSection, ViewMode};

fn native_filter_label() -> SharedString {
    match HostPlatform::current() {
        HostPlatform::Linux => t("manage.recomps.filter.linux_only"),
        HostPlatform::Mac => t("manage.recomps.filter.macos_only"),
        HostPlatform::Windows => t("manage.recomps.filter.native_only"),
    }
}

impl RecompsSection {
    /// Primary toolbar: search input, sort select, layout switcher, ROM folders
    /// button (with ready count when ROMs are detected), and catalog refresh.
    pub(super) fn render_toolbar(&self, ready_count: usize, cx: &mut Context<Self>) -> AnyElement {
        let rom_label = if ready_count > 0 {
            t_args(
                "manage.recomps.action.rom_folders_ready",
                &[("count", &ready_count.to_string())],
            )
        } else {
            t("manage.recomps.action.rom_folders")
        };

        h_flex()
            .flex_wrap()
            .items_center()
            .gap_2p5()
            .child(
                div()
                    .flex_1()
                    .min_w(rems(14.))
                    .child(Input::new(&self.search_input).cleanable(true)),
            )
            .child(div().w(rems(11.5)).child(Select::new(&self.sort_select)))
            .child(
                ButtonGroup::new("recomp-layout")
                    .outline()
                    .small()
                    .children(
                        [
                            ("recomp-layout-grid", IconName::LayoutGrid, ViewMode::Grid),
                            ("recomp-layout-wide", IconName::Rows3, ViewMode::Wide),
                            ("recomp-layout-list", IconName::List, ViewMode::List),
                        ]
                        .into_iter()
                        .map(|(id, icon, mode)| {
                            let label = mode.label();
                            let sel = id.to_string();
                            Button::new(id)
                                .debug_selector(move || sel.clone())
                                .icon(icon)
                                .selected(self.layout == mode)
                                .tooltip(label.clone())
                                .accessibility_label(label)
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
                    .icon(IconName::RefreshCw)
                    .loading(self.reloading)
                    .accessibility_label(t("manage.recomps.action.reload"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.fetch_catalog(true, window, cx);
                    })),
            )
            .into_any_element()
    }

    /// Secondary strip: segmented `All | Consoles | PC` scope, top console
    /// quick chips, searchable `All platforms` picker, and right-aligned
    /// `Linux only` toggle (hidden on Windows).
    pub(super) fn render_filter_strip(
        &self,
        active_filters: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (muted, border, primary, fg, success, radius) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.border,
                theme.primary,
                theme.foreground,
                theme.success,
                theme.radius,
            )
        };
        let show_native_toggle = !cfg!(windows);
        let quick_consoles: Vec<(String, String, usize)> = self
            .origin_counts
            .iter()
            .filter(|(id, _, _)| !id.eq_ignore_ascii_case("pc"))
            .take(QUICK_ORIGIN_LIMIT)
            .cloned()
            .collect();

        let pc_selected = self
            .selected_origin
            .as_deref()
            .is_some_and(|o| o.eq_ignore_ascii_case("pc"));
        let all_scope_active = !self.consoles_only && self.selected_origin.is_none();
        let consoles_scope_active = self.consoles_only && self.selected_origin.is_none();

        h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .child(
                ButtonGroup::new("recomp-scope")
                    .outline()
                    .xsmall()
                    .child(
                        Button::new("recomp-scope-all")
                            .debug_selector(|| "recomp-scope-all".to_string())
                            .selected(all_scope_active)
                            .label(t("manage.recomps.scope.all"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.select_scope_all(window, cx);
                            })),
                    )
                    .child(
                        Button::new("recomp-scope-consoles")
                            .debug_selector(|| "recomp-scope-consoles".to_string())
                            .selected(consoles_scope_active)
                            .label(t("manage.recomps.scope.consoles"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.select_scope_consoles(window, cx);
                            })),
                    )
                    .child(
                        Button::new("recomp-scope-pc")
                            .debug_selector(|| "recomp-scope-pc".to_string())
                            .selected(pc_selected)
                            .label(t("manage.recomps.scope.pc"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.select_origin(Some("pc".to_string()), window, cx);
                            })),
                    ),
            )
            .when(!quick_consoles.is_empty(), |row| {
                row.child(div().w(px(1.)).h(rems(1.)).mx_0p5().bg(border))
                    .children(quick_consoles.into_iter().map(|(id, label, count)| {
                        let active = self.selected_origin.as_deref() == Some(id.as_str());
                        let id_click = id.clone();
                        let pill_id = format!("recomp-origin-{id}");
                        div()
                            .id(ElementId::Name(pill_id.clone().into()))
                            .debug_selector(move || pill_id.clone())
                            .cursor_pointer()
                            .px_2p5()
                            .py_1()
                            .rounded(radius)
                            .border_1()
                            .border_color(if active { primary } else { border })
                            .text_xs()
                            .font_medium()
                            .text_color(if active { fg } else { muted })
                            .child(SharedString::from(format!("{label} ({count})")))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let next =
                                    if this.selected_origin.as_deref() == Some(id_click.as_str()) {
                                        None
                                    } else {
                                        Some(id_click.clone())
                                    };
                                this.select_origin(next, window, cx);
                            }))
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
                    h_flex()
                        .id("recomp-native-only")
                        .debug_selector(|| "recomp-native-only".to_string())
                        .cursor_pointer()
                        .items_center()
                        .gap_1p5()
                        .px_2p5()
                        .py_1()
                        .rounded(radius)
                        .border_1()
                        .border_color(if active { success.opacity(0.5) } else { border })
                        .when(active, |el| el.bg(success.opacity(0.14)))
                        .text_xs()
                        .font_medium()
                        .text_color(if active { success } else { muted })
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
                .border_color(primary.opacity(0.35))
                .bg(primary.opacity(0.08))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .w(rems(0.45))
                                .h(rems(0.45))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(primary),
                        )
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
                        .label(toggle_label)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.featured_expanded = !this.featured_expanded;
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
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
