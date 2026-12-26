//! Page header (`PageHeader("Emulators")` with compact capsule actions) and
//! unified search, attention, and manufacturer filter bar for [`EmulatorsView`].

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_engines::{EngineKind, EngineRef, Host, systems};
use irori_ui::backend;
use irori_ui::components::PageHeader;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible, visible_size};
use irori_ui::theme::UiColors;

use super::source_dialog::{SourceTab, open_add_source_dialog};
use super::ui::{MakerFilter, btn, can_install_choice, install_choice, system_needs_attention};
use super::{
    EmulatorsTab, EmulatorsView, bios_dialog, catalogs_dialog, cores, open_emulation_setup, ops,
    retro,
};
use crate::common::{
    PILL, capsule_input, plain_tooltip, responsive_page_header, tonal_pill_surface,
};

pub(super) struct HeaderMetrics {
    pub updates_count: usize,
    pub catalog_updates_count: usize,
    pub ra_cores_installed: usize,
    pub ra_cores_total: usize,
    pub ready_systems: usize,
    pub missing_emulators: Vec<(EngineRef, bool)>,
    pub missing_bios_count: usize,
    pub systems_attention: usize,
}

fn dot_outline_btn(
    id: &'static str,
    icon: IconName,
    label: SharedString,
    dot: Option<Hsla>,
    tooltip: Option<SharedString>,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> AnyElement {
    Button::new(id)
        .debug_selector(move || id.into())
        .outline()
        .small()
        .rounded(PILL)
        .icon(icon)
        .accessibility_label(label.clone())
        .when_some(tooltip, |b, tip| b.tooltip(tip))
        .child(
            h_flex()
                .gap_1p5()
                .items_center()
                .child(label)
                .when_some(dot, |row, col| {
                    row.child(div().size(rems(0.45)).rounded_full().bg(col))
                }),
        )
        .on_click(on_click)
        .into_any_element()
}

impl EmulatorsView {
    pub(super) fn compute_header_metrics(&self, cx: &Context<Self>) -> HeaderMetrics {
        let (host, has_fp) = (Host::current(), irori_engines::flatpak::is_available());
        let updates_count = self.statuses.as_ref().map_or(0, |s| {
            s.iter()
                .filter(|st| !st.effective_track_only && self.latest_update(st).is_some())
                .count()
        });
        let catalog_updates_count = self.statuses.as_ref().map_or(0, |s| {
            s.iter()
                .filter(|st| self.latest_update(st).is_some())
                .count()
        });
        let (ra_cores_installed, ra_cores_total) = self
            .statuses
            .as_ref()
            .and_then(|list| {
                list.iter()
                    .find(|s| s.manifest.kind == EngineKind::Retroarch)
            })
            .map(|ra| {
                let inst = ra
                    .manifest
                    .cores
                    .iter()
                    .filter(|c| ra.has_core(&c.id))
                    .count();
                (inst, ra.manifest.cores.len())
            })
            .unwrap_or_else(|| {
                (
                    0,
                    irori_engines::engine("retroarch").map_or(0, |m| m.cores.len()),
                )
            });

        let ready_systems = self.statuses.as_ref().map_or(0, |statuses| {
            systems::all()
                .iter()
                .filter(|sys| self.system_standing(&sys.id, statuses, cx).2)
                .count()
        });

        let (mut missing_emulators, mut missing_bios_count, mut systems_attention) =
            (Vec::<(EngineRef, bool)>::new(), 0usize, 0usize);
        if let Some(statuses) = self.statuses.as_ref() {
            for sys in systems::all() {
                let (count, chosen, ready, bios_warn) = self.system_standing(&sys.id, statuses, cx);
                if system_needs_attention(count, ready, bios_warn) {
                    systems_attention += 1;
                }
                if count > 0 && bios_warn {
                    missing_bios_count += 1;
                }
                if count > 0
                    && !ready
                    && self.system_download_percent(&sys.id, cx).is_none()
                    && let Some(choice) =
                        chosen.or_else(|| irori_engines::choices_for(&sys.id).into_iter().next())
                    && let Some(st) = statuses.iter().find(|s| s.manifest.id == choice.engine)
                    && can_install_choice(&choice, st, host, has_fp)
                    && !missing_emulators.iter().any(|(c, _)| c == &choice)
                {
                    missing_emulators.push((choice, st.is_installed()));
                }
            }
        }

        HeaderMetrics {
            updates_count,
            catalog_updates_count,
            ra_cores_installed,
            ra_cores_total,
            ready_systems,
            missing_emulators,
            missing_bios_count,
            systems_attention,
        }
    }

    pub(super) fn library_banner(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        use gpui_kit::{Image, ImageFormat, img, linear_color_stop, linear_gradient};
        use std::sync::{Arc, OnceLock};
        static PAD: OnceLock<Arc<Image>> = OnceLock::new();
        let c = UiColors::of(cx);
        let width = self.grid_width.get();
        let wide = if width > px(0.) {
            width
        } else {
            visible_size(window).width
        } > window.rem_size() * 39.;
        let games = self.counts.values().sum::<usize>();
        let platforms = self.counts.values().filter(|n| **n > 0).count();
        let title = match games {
            0 => t("manage.emulators.folders.none_found"),
            1 => super::ui::games_label(1),
            _ if platforms == 1 => super::ui::games_label(games),
            _ => t_args(
                "manage.emulators.folders.found",
                &[
                    ("games", &games.to_string()),
                    ("systems", &platforms.to_string()),
                ],
            ),
        };
        let content = gpui_kit::component::v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .p_4()
            .child(div().font_semibold().text_lg().child(title))
            .child(
                div()
                    .text_sm()
                    .text_color(c.muted)
                    .child(t("manage.setup.folders.intro")),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        btn("emulators-import", t("manage.setup.open"))
                            .debug_selector(|| "emulators-import".into())
                            .small()
                            .primary()
                            .icon(IconName::FolderPlus)
                            .on_click(|_, w, cx| irori_ui::hooks::import_folder(None, w, cx)),
                    )
                    .child(
                        btn("setup-emulation", t("manage.emulators.rom_folders"))
                            .small()
                            .debug_selector(|| "setup-emulation".into())
                            .outline()
                            .icon(IconName::FolderOpen)
                            .on_click(|_, window, cx| open_emulation_setup(window, cx)),
                    )
                    .child(
                        btn("emulators-scraper", "ScreenScraper".into())
                            .debug_selector(|| "emulators-scraper".into())
                            .small()
                            .outline()
                            .icon(IconName::Images)
                            .on_click(|_, _, cx| {
                                irori_ui::navigate(
                                    irori_ui::Route::Settings("field:panel.screenscraper".into()),
                                    cx,
                                )
                            }),
                    ),
            );
        h_flex()
            .relative()
            .w_full()
            .rounded(rems(1.))
            .overflow_hidden()
            .border_1()
            .border_color(c.hairline)
            .bg(c.secondary)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(rems(1.))
                    .bg(linear_gradient(
                        110.,
                        linear_color_stop(cx.theme().blue.opacity(0.09), 0.),
                        linear_color_stop(c.primary.opacity(0.22), 1.),
                    )),
            )
            .child(content)
            .when(wide, |row| {
                row.child(
                    img(PAD
                        .get_or_init(|| {
                            Arc::new(Image::from_bytes(
                                ImageFormat::Svg,
                                include_bytes!("library.svg").to_vec(),
                            ))
                        })
                        .clone())
                    .w(gpui_kit::relative(0.38))
                    .h(rems(9.)),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_page_header(
        &self,
        metrics: &HeaderMetrics,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let info_fg = legible(c.info, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
        let retro_connected = self.retro.read(cx).account().is_some();
        let retro_entity = self.retro.clone();

        let app = backend(cx).settings.app();
        let bios_folder = app.bios_folder.clone();
        let system_bios_count = app
            .system_bios_folders
            .values()
            .filter(|v| !v.trim().is_empty())
            .count();
        let has_bios_folder = !bios_folder.trim().is_empty() || system_bios_count > 0;
        let bios_tip: SharedString = if !bios_folder.trim().is_empty() {
            bios_folder.clone().into()
        } else if system_bios_count > 0 {
            t_args(
                "manage.emulators.bios.configured_count",
                &[("count", &system_bios_count.to_string())],
            )
        } else {
            t("manage.emulators.bios.description")
        };
        let bios_open_path = (!bios_folder.trim().is_empty()).then(|| PathBuf::from(&bios_folder));
        let (ra_inst, ra_total, updates) = (
            metrics.ra_cores_installed,
            metrics.ra_cores_total,
            metrics.updates_count,
        );

        let mut actions: Vec<AnyElement> = Vec::with_capacity(5);
        if updates > 0 {
            let update_style = ButtonCustomVariant::new(cx)
                .color(c.info.opacity(0.14))
                .foreground(info_fg)
                .hover(c.info.opacity(0.22))
                .active(c.info.opacity(0.28));
            actions.push(
                Button::new("emulators-update-all")
                    .debug_selector(|| "emulators-update-all".into())
                    .custom(update_style)
                    .small()
                    .rounded(PILL)
                    .border_1()
                    .border_color(c.info.opacity(0.38))
                    .icon(IconName::RefreshCw)
                    .label(t_args(
                        "manage.emulators.hero.update_all",
                        &[("count", &updates.to_string())],
                    ))
                    .on_click(cx.listener(|this, _, _, cx| this.update_all_engines(cx)))
                    .into_any_element(),
            );
        }

        let bios_dot = if metrics.missing_bios_count > 0 {
            Some(c.warning)
        } else if has_bios_folder {
            Some(c.success)
        } else {
            None
        };
        let is_catalog = self.active_tab == EmulatorsTab::Catalog;
        if is_catalog {
            actions.push(dot_outline_btn(
                "emulators-bios-btn",
                IconName::Cpu,
                t("manage.emulators.bios.button"),
                bios_dot,
                Some(bios_tip),
                |_, window, cx| bios_dialog::open_bios_dialog(window, cx),
            ));
            actions.push(
                btn(
                    "emulators-catalogs-btn",
                    t("manage.emulators.catalog.catalogs_button"),
                )
                .debug_selector(|| "emulators-catalogs-btn".into())
                .outline()
                .small()
                .icon(IconName::Globe)
                .on_click(|_, window, cx| catalogs_dialog::open_catalogs_dialog(window, cx))
                .into_any_element(),
            );
            actions.push(
                btn(
                    "emulators-add-source-btn",
                    t("manage.emulators.catalog.add_button"),
                )
                .debug_selector(|| "emulators-add-source-btn".into())
                .primary()
                .small()
                .icon(IconName::Plus)
                .on_click(|_, window, cx| {
                    open_add_source_dialog(SourceTab::Repository, None, window, cx)
                })
                .into_any_element(),
            );
        } else {
            actions.push(dot_outline_btn(
                "emulators-bios-btn",
                IconName::Cpu,
                t("manage.emulators.bios.button"),
                bios_dot,
                Some(bios_tip),
                |_, window, cx| bios_dialog::open_bios_dialog(window, cx),
            ));
            actions.push(dot_outline_btn(
                "emulators-achievements-btn",
                IconName::Trophy,
                t("manage.emulators.tab.achievements"),
                retro_connected.then_some(c.success),
                None,
                move |_, window, cx| retro::open_retro_dialog(retro_entity.clone(), window, cx),
            ));
        }
        let more_btn = self.render_more_menu_button(is_catalog, ra_inst, ra_total, bios_open_path);
        actions.push(more_btn);

        let avail_w = if self.grid_width.get() > px(0.) {
            self.grid_width.get()
        } else {
            visible_size(window).width - window.rem_size() * 3.
        };
        let actions_row = h_flex()
            .gap_2()
            .flex_wrap()
            .items_center()
            .children(actions)
            .into_any_element();
        responsive_page_header(
            avail_w,
            if updates > 0 { 47. } else { 37. },
            PageHeader::new(t("manage.emulators.title")),
            actions_row,
            window,
        )
    }

    fn render_more_menu_button(
        &self,
        is_catalog: bool,
        ra_inst: usize,
        ra_total: usize,
        bios_open_path: Option<PathBuf>,
    ) -> AnyElement {
        let retro_for_menu = self.retro.clone();
        Button::new("emulators-more-btn")
            .debug_selector(|| "emulators-more-btn".into())
            .outline()
            .small()
            .compact()
            .rounded(PILL)
            .icon(IconName::Ellipsis)
            .accessibility_label(t("manage.emulators.more"))
            .dropdown_menu(move |menu, _, _| {
                let mut menu = menu.item(
                    PopupMenuItem::new(t_args(
                        "manage.emulators.cores.button",
                        &[
                            ("installed", &ra_inst.to_string()),
                            ("total", &ra_total.to_string()),
                        ],
                    ))
                    .icon(IconName::Layers)
                    .on_click(|_, window, cx| cores::open_cores_dialog(window, cx)),
                );
                if is_catalog {
                    let retro_ent = retro_for_menu.clone();
                    menu = menu.item(
                        PopupMenuItem::new(t("manage.emulators.tab.achievements"))
                            .icon(IconName::Trophy)
                            .on_click(move |_, window, cx| {
                                retro::open_retro_dialog(retro_ent.clone(), window, cx)
                            }),
                    );
                } else {
                    menu = menu
                        .item(
                            PopupMenuItem::new(t("manage.emulators.catalog.catalogs_button"))
                                .icon(IconName::Globe)
                                .on_click(|_, window, cx| {
                                    catalogs_dialog::open_catalogs_dialog(window, cx)
                                }),
                        )
                        .item(
                            PopupMenuItem::new(t("manage.emulators.custom.add"))
                                .icon(IconName::Plus)
                                .on_click(|_, window, cx| {
                                    open_add_source_dialog(SourceTab::Repository, None, window, cx)
                                }),
                        );
                }
                if let Some(bios_dir) = bios_open_path.clone() {
                    menu = menu.item(
                        PopupMenuItem::new(t("manage.emulators.bios.open_folder"))
                            .icon(IconName::FolderOpen)
                            .on_click(move |_, _, cx| cx.reveal_path(&bios_dir)),
                    );
                }
                menu = menu.item(
                    PopupMenuItem::new(t("manage.emulators.portable.emulators_folder"))
                        .icon(IconName::FolderSearch)
                        .on_click(|_, window, cx| {
                            open_add_source_dialog(SourceTab::Portable, None, window, cx)
                        }),
                );
                menu.separator().item(
                    PopupMenuItem::new(t("manage.emulators.artwork_link"))
                        .icon(IconName::Image)
                        .on_click(|_, _, cx| {
                            irori_ui::navigate(irori_ui::Route::Settings("media".into()), cx);
                        }),
                )
            })
            .into_any_element()
    }

    /// Dialogs reuse the existing managers, preserving the current tab and search.
    pub(super) fn tool_shortcuts(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let shortcut = |id: &'static str, label| {
            btn(id, label)
                .debug_selector(move || id.into())
                .small()
                .ghost()
        };
        let sources = shortcut("emulators-sources", t("manage.emulators.tab.sources"))
            .dropdown_caret(true)
            .dropdown_menu(|mut menu, _, _| {
                menu = menu.item(
                    PopupMenuItem::new(t("manage.emulators.catalog.catalogs_button"))
                        .icon(IconName::Globe)
                        .on_click(|_, w, cx| catalogs_dialog::open_catalogs_dialog(w, cx)),
                );
                for (tab, label) in [
                    (
                        SourceTab::Repository,
                        "manage.emulators.source.tab.repository",
                    ),
                    (SourceTab::Portable, "manage.emulators.source.tab.portable"),
                    (SourceTab::Local, "manage.emulators.source.tab.local"),
                ] {
                    menu = menu.item(
                        PopupMenuItem::new(t(label))
                            .on_click(move |_, w, cx| open_add_source_dialog(tab, None, w, cx)),
                    );
                }
                menu
            });
        let owner = cx.weak_entity();
        vec![
            shortcut("emulators-cores", t("manage.emulators.tab.cores"))
                .tooltip(t("manage.emulators.cores.dialog_title"))
                .on_click(|_, w, cx| cores::open_cores_dialog(w, cx))
                .into_any_element(),
            shortcut("emulators-roms", "ROMs".into())
                .tooltip(t("manage.emulators.rom_folders"))
                .on_click(|_, w, cx| open_emulation_setup(w, cx))
                .into_any_element(),
            sources.into_any_element(),
            shortcut("emulators-scummvm", "ScummVM".into())
                .tooltip(t("manage.scummvm_import.title"))
                .on_click(move |_, w, cx| {
                    let owner = owner.clone();
                    crate::start_scummvm_import_with_toast(
                        Box::new(move |cx| {
                            if let Some(view) = owner.upgrade() {
                                view.update(cx, |_, cx| cx.notify());
                            }
                        }),
                        w,
                        cx,
                    )
                })
                .into_any_element(),
        ]
    }

    pub(super) fn platform_search(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let search_icon = Icon::new(IconName::Search)
            .xsmall()
            .text_color(c.muted)
            .into_any_element();
        div()
            .flex_1()
            .min_w(rems(17.))
            .max_w_full()
            .debug_selector(|| "emulators-search".into())
            .child(capsule_input(
                &self.search,
                Some(search_icon),
                true,
                true,
                window,
                cx,
            ))
            .into_any_element()
    }

    pub(super) fn render_filter_bar(
        &self,
        metrics: HeaderMetrics,
        matches: Option<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let attention_tip: SharedString =
            ops::attention_summary(metrics.missing_emulators.len(), metrics.missing_bios_count)
                .into();
        let installed_active = self.installed_only && !self.attention_only;
        let maker = self.maker_filter;
        let owner = cx.weak_entity();
        let menu = btn("emulators-maker", maker.label())
            .debug_selector(|| "emulators-maker".into())
            .outline()
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for filter in MakerFilter::ALL {
                    let owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::element(move |_, _| {
                            div()
                                .debug_selector(move || filter.id().into())
                                .child(filter.label())
                        })
                        .checked(filter == maker)
                        .on_click(move |_, _, cx| {
                            if let Some(view) = owner.upgrade() {
                                view.update(cx, |this, cx| {
                                    this.maker_filter = filter;
                                    this.attention_only = false;
                                    cx.notify();
                                });
                            }
                        }),
                    );
                }
                menu
            });
        gpui_kit::component::v_flex()
            .gap_2()
            .w_full()
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(self.platform_search(window, cx))
                    .child(menu)
                    .child(
                        tonal_pill_surface(
                            "maker-filter-installed",
                            installed_active,
                            c.primary,
                            cx,
                        )
                        .debug_selector(|| "maker-filter-installed".into())
                        .px_2p5()
                        .py_1()
                        .gap_1p5()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.installed_only = !this.installed_only;
                            this.attention_only = false;
                            cx.notify();
                        }))
                        .child(t("manage.emulators.filter.installed"))
                        .when(metrics.ready_systems > 0, |r| {
                            r.child(
                                div()
                                    .px_1p5()
                                    .rounded_full()
                                    .text_xs()
                                    .font_semibold()
                                    .bg(c.fg.opacity(if installed_active { 0.12 } else { 0.08 }))
                                    .child(metrics.ready_systems.to_string()),
                            )
                        }),
                    )
                    .when(metrics.systems_attention > 0, |row| {
                        let active = self.attention_only;
                        let label = if metrics.systems_attention == 1 {
                            t("manage.emulators.attention_one")
                        } else {
                            t_args(
                                "manage.emulators.attention_other",
                                &[("count", &metrics.systems_attention.to_string())],
                            )
                        };
                        let tip = attention_tip.clone();
                        row.child(
                            h_flex()
                                .id("systems-attention-badge")
                                .debug_selector(|| "systems-attention-badge".into())
                                .keyboard_focusable(cx)
                                .cursor_pointer()
                                .items_center()
                                .gap_1p5()
                                .px_2p5()
                                .py_1()
                                .rounded_full()
                                .border_1()
                                .text_xs()
                                .font_semibold()
                                .bg(c.warning.opacity(if active { 0.24 } else { 0.12 }))
                                .border_color(if active {
                                    c.warning
                                } else {
                                    c.warning.opacity(0.38)
                                })
                                .text_color(c.warn_fg)
                                .when(!tip.is_empty(), |d| {
                                    d.tooltip(move |w, cx| plain_tooltip(tip.clone(), w, cx))
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.attention_only = !this.attention_only;
                                    cx.notify();
                                }))
                                .child(Icon::new(IconName::TriangleAlert).xsmall())
                                .child(label),
                        )
                    })
                    .when(!metrics.missing_emulators.is_empty(), |row| {
                        let missing = metrics.missing_emulators;
                        row.child(
                            btn(
                                "emulators-install-missing",
                                t_args(
                                    "manage.emulators.attention.install_missing",
                                    &[("count", &missing.len().to_string())],
                                ),
                            )
                            .debug_selector(|| "emulators-install-missing".into())
                            .primary()
                            .icon(IconName::Download)
                            .on_click(move |_, _, cx| {
                                for (choice, eng_inst) in &missing {
                                    install_choice(choice, *eng_inst, cx);
                                }
                            }),
                        )
                    })
                    .when_some(matches, |row, n| {
                        row.child(super::ui::neutral_pill(
                            format!("{} · {n}", t("manage.emulators.tab.platforms")),
                            cx,
                        ))
                    }),
            )
            .into_any_element()
    }
}
