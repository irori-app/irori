//! Primary toolbar and quick-filter strip renderers for [`RecompsSection`].

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::{Button, ButtonGroup, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::select::Select;
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _, StyledExt as _, h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_ui::i18n::{t, t_args};

use super::folders::open_recomp_folders_dialog;
use super::{PAGE, QUICK_ORIGIN_LIMIT, RecompsSection, ViewMode};

impl RecompsSection {
    /// Primary toolbar: search input, console dropdown, sort select, layout
    /// switcher, ROM folders button, and catalog refresh button.
    pub(super) fn render_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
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
            .child(div().w(rems(13.5)).child(Select::new(&self.origin_select)))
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
                    .label(t("manage.recomps.action.rom_folders"))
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

    /// Secondary strip: quick console pills, quick toggle filters, and inline
    /// `Clear filters` button whenever any filter or search query is active.
    pub(super) fn render_filter_strip(
        &self,
        active_filters: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (muted, border, primary, fg, radius) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.border,
                theme.primary,
                theme.foreground,
                theme.radius,
            )
        };
        let show_native_toggle = !cfg!(windows);
        let quick_origins: Vec<(String, String, usize)> = self
            .origin_counts
            .iter()
            .take(QUICK_ORIGIN_LIMIT)
            .cloned()
            .collect();

        h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .when(!quick_origins.is_empty(), |row| {
                let all_active = self.selected_origin.is_none();
                row.child(
                    div()
                        .id("recomp-origin-all")
                        .cursor_pointer()
                        .px_2p5()
                        .py_1()
                        .rounded(radius)
                        .border_1()
                        .border_color(if all_active { primary } else { border })
                        .text_xs()
                        .font_medium()
                        .text_color(if all_active { fg } else { muted })
                        .child(t("manage.recomps.origins.all"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.select_origin(None, window, cx);
                        })),
                )
                .children(quick_origins.into_iter().map(|(id, label, count)| {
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
                            this.select_origin(Some(id_click.clone()), window, cx);
                        }))
                }))
            })
            .child(div().flex_1().min_w(rems(1.)))
            .when(show_native_toggle, |row| {
                row.child(
                    Button::new("recomp-native-only")
                        .outline()
                        .xsmall()
                        .selected(self.native_only)
                        .label(t("manage.recomps.filter.native_only"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.native_only = !this.native_only;
                            this.visible = PAGE;
                            this.persist_prefs(cx);
                            cx.notify();
                        })),
                )
            })
            .child(
                Button::new("recomp-consoles-only")
                    .debug_selector(|| "recomp-consoles-only".to_string())
                    .outline()
                    .xsmall()
                    .selected(self.consoles_only)
                    .label(t("manage.recomps.filter.consoles_only"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.consoles_only = !this.consoles_only;
                        if this.consoles_only
                            && this
                                .selected_origin
                                .as_deref()
                                .is_some_and(|o| o.eq_ignore_ascii_case("pc"))
                        {
                            this.selected_origin = None;
                            this.origin_select.update(cx, |select, cx| {
                                select.set_selected_index(
                                    Some(IndexPath::default().row(0)),
                                    window,
                                    cx,
                                );
                            });
                        }
                        this.visible = PAGE;
                        this.persist_prefs(cx);
                        cx.notify();
                    })),
            )
            .child(
                Button::new("recomp-steam-deck")
                    .debug_selector(|| "recomp-steam-deck".to_string())
                    .outline()
                    .xsmall()
                    .selected(self.steam_deck_only)
                    .label(t("manage.recomps.filter.steam_deck"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.steam_deck_only = !this.steam_deck_only;
                        this.visible = PAGE;
                        this.persist_prefs(cx);
                        cx.notify();
                    })),
            )
            .child(
                Button::new("recomp-hide-installed")
                    .debug_selector(|| "recomp-hide-installed".to_string())
                    .outline()
                    .xsmall()
                    .selected(self.hide_installed)
                    .label(t("manage.recomps.filter.hide_installed"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.hide_installed = !this.hide_installed;
                        this.visible = PAGE;
                        this.persist_prefs(cx);
                        cx.notify();
                    })),
            )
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
