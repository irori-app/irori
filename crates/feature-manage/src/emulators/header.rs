//! Page header (`PageHeader("Emulators")` with compact capsule actions) and
//! unified search, attention, and manufacturer filter bar for [`EmulatorsView`].

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_engines::{EngineKind, EngineRef, Host, systems};
use irori_ui::backend;
use irori_ui::components::PageHeader;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible, visible_size};
use irori_ui::surface::{hairline_color, hover_wash};

use super::ui::{MakerFilter, can_install_engine, install_choice, system_needs_attention};
use super::{
    EmulatorsView, bios_dialog, cores, open_custom_engine_dialog, open_emulation_setup, ops, retro,
};
use crate::common::{PILL, capsule_input, plain_tooltip};

pub(super) struct HeaderMetrics {
    pub updates_count: usize,
    pub ra_cores_installed: usize,
    pub ra_cores_total: usize,
    pub ready_systems: usize,
    pub missing_emulators: Vec<(EngineRef, bool)>,
    pub missing_bios_count: usize,
    pub systems_attention: usize,
}

impl EmulatorsView {
    pub(super) fn compute_header_metrics(&self, cx: &Context<Self>) -> HeaderMetrics {
        let host = Host::current();
        let has_fp = irori_engines::flatpak::is_available();
        let updates_count = self.statuses.as_ref().map_or(0, |s| {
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
                let total = irori_engines::engine("retroarch").map_or(0, |m| m.cores.len());
                (0, total)
            });

        let ready_systems = self.statuses.as_ref().map_or(0, |statuses| {
            systems::all()
                .iter()
                .filter(|sys| self.system_standing(&sys.id, statuses, cx).2)
                .count()
        });

        let mut missing_emulators = Vec::<(EngineRef, bool)>::new();
        let mut missing_bios_count = 0usize;
        let mut systems_attention = 0usize;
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
                    && (can_install_engine(&st.manifest, host, has_fp)
                        || (choice.core.is_some() && st.is_installed()))
                    && !missing_emulators.iter().any(|(c, _)| c == &choice)
                {
                    missing_emulators.push((choice, st.is_installed()));
                }
            }
        }

        HeaderMetrics {
            updates_count,
            ra_cores_installed,
            ra_cores_total,
            ready_systems,
            missing_emulators,
            missing_bios_count,
            systems_attention,
        }
    }

    pub(super) fn render_page_header(
        &self,
        metrics: &HeaderMetrics,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (success, warning, info, bg, secondary) = (
            theme.success,
            theme.warning,
            theme.info,
            theme.background,
            theme.secondary,
        );
        let info_fg = legible(info, &[bg, secondary], TEXT_CONTRAST, cx);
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

        let ra_cores_installed = metrics.ra_cores_installed;
        let ra_cores_total = metrics.ra_cores_total;
        let updates_count = metrics.updates_count;
        let missing_bios_count = metrics.missing_bios_count;

        let mut actions: Vec<AnyElement> = Vec::with_capacity(5);
        if updates_count > 0 {
            let update_style = ButtonCustomVariant::new(cx)
                .color(info.opacity(0.14))
                .foreground(info_fg)
                .hover(info.opacity(0.22))
                .active(info.opacity(0.28));
            actions.push(
                Button::new("emulators-update-all")
                    .debug_selector(|| "emulators-update-all".into())
                    .custom(update_style)
                    .small()
                    .rounded(PILL)
                    .border_1()
                    .border_color(info.opacity(0.38))
                    .icon(IconName::RefreshCw)
                    .label(t_args(
                        "manage.emulators.hero.update_all",
                        &[("count", &updates_count.to_string())],
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.update_all_engines(cx);
                    }))
                    .into_any_element(),
            );
        }

        let bios_label = t("manage.emulators.bios.button");
        let achievements_label = t("manage.emulators.tab.achievements");

        actions.push(
            Button::new("setup-emulation")
                .debug_selector(|| "setup-emulation".into())
                .primary()
                .small()
                .rounded(PILL)
                .icon(IconName::FolderPlus)
                .label(t("manage.setup.open"))
                .on_click(|_, window, cx| open_emulation_setup(window, cx))
                .into_any_element(),
        );
        actions.push(
            Button::new("emulators-bios-btn")
                .debug_selector(|| "emulators-bios-btn".into())
                .outline()
                .small()
                .rounded(PILL)
                .icon(IconName::Cpu)
                .accessibility_label(bios_label.clone())
                .tooltip(bios_tip)
                .child(h_flex().gap_1p5().items_center().child(bios_label).when(
                    missing_bios_count > 0 || has_bios_folder,
                    |row| {
                        row.child(div().size(rems(0.45)).rounded_full().bg(
                            if missing_bios_count > 0 {
                                warning
                            } else {
                                success
                            },
                        ))
                    },
                ))
                .on_click(|_, window, cx| bios_dialog::open_bios_dialog(window, cx))
                .into_any_element(),
        );
        actions.push(
            Button::new("emulators-achievements-btn")
                .debug_selector(|| "emulators-achievements-btn".into())
                .outline()
                .small()
                .rounded(PILL)
                .icon(IconName::Trophy)
                .accessibility_label(achievements_label.clone())
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .child(achievements_label)
                        .when(retro_connected, |row| {
                            row.child(div().size(rems(0.45)).rounded_full().bg(success))
                        }),
                )
                .on_click(move |_, window, cx| {
                    retro::open_retro_dialog(retro_entity.clone(), window, cx)
                })
                .into_any_element(),
        );
        actions.push(
            Button::new("emulators-more-btn")
                .debug_selector(|| "emulators-more-btn".into())
                .outline()
                .small()
                .compact()
                .rounded(PILL)
                .icon(IconName::Ellipsis)
                .accessibility_label(t("manage.emulators.more"))
                .dropdown_menu(move |menu, _, _| {
                    let mut menu = menu
                        .item(
                            PopupMenuItem::new(t_args(
                                "manage.emulators.cores.button",
                                &[
                                    ("installed", &ra_cores_installed.to_string()),
                                    ("total", &ra_cores_total.to_string()),
                                ],
                            ))
                            .icon(IconName::Layers)
                            .on_click(|_, window, cx| cores::open_cores_dialog(window, cx)),
                        )
                        .item(
                            PopupMenuItem::new(t("manage.emulators.custom.add"))
                                .icon(IconName::Plus)
                                .on_click(|_, window, cx| {
                                    open_custom_engine_dialog(None, window, cx)
                                }),
                        );
                    if let Some(bios_dir) = bios_open_path.clone() {
                        menu = menu.item(
                            PopupMenuItem::new(t("manage.emulators.bios.open_folder"))
                                .icon(IconName::FolderOpen)
                                .on_click(move |_, _, cx| cx.reveal_path(&bios_dir)),
                        );
                    }
                    menu.separator().item(
                        PopupMenuItem::new(t("manage.emulators.artwork_link"))
                            .icon(IconName::Image)
                            .on_click(|_, _, cx| {
                                irori_ui::navigate(
                                    irori_ui::Route::Settings("advanced/artwork".into()),
                                    cx,
                                );
                            }),
                    )
                })
                .into_any_element(),
        );

        // `PageHeader` does not wrap its trailing actions row; drop actions to
        // a wrapping row below the title when the content pane is too narrow to
        // keep the title single-line alongside all capsule buttons.
        let rem = window.rem_size();
        let avail_w = if self.grid_width.get() > px(0.) {
            self.grid_width.get()
        } else {
            visible_size(window).width - rem * 3.
        };
        let min_inline_rem = if updates_count > 0 { 47. } else { 37. };
        let title = t("manage.emulators.title");
        if avail_w >= rem * min_inline_rem {
            let mut header = PageHeader::new(title);
            for action in actions {
                header = header.action(action);
            }
            header.into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_2p5()
                .child(PageHeader::new(title))
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .flex_wrap()
                        .items_center()
                        .children(actions),
                )
                .into_any_element()
        }
    }

    pub(super) fn render_filter_bar(
        &self,
        metrics: HeaderMetrics,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (radius_lg, secondary, bg, primary, muted, fg, warning) = (
            theme.radius_lg,
            theme.secondary,
            theme.background,
            theme.primary,
            theme.muted_foreground,
            theme.foreground,
            theme.warning,
        );
        let hairline = hairline_color(cx);
        let hover = hover_wash(cx);
        let active_primary_fg = legible(primary, &[bg, secondary], TEXT_CONTRAST, cx);
        let warn_fg = legible(warning, &[bg, secondary], TEXT_CONTRAST, cx);
        let ready_systems = metrics.ready_systems;
        let systems_attention = metrics.systems_attention;
        let missing_bios_count = metrics.missing_bios_count;
        let missing_emulators = metrics.missing_emulators;
        let attention_tip: SharedString =
            ops::attention_summary(missing_emulators.len(), missing_bios_count).into();

        let search_icon = Icon::new(IconName::Search)
            .xsmall()
            .flex_shrink_0()
            .text_color(muted)
            .into_any_element();

        h_flex()
            .w_full()
            .px_3()
            .py_2()
            .gap_3()
            .flex_wrap()
            .items_center()
            .justify_between()
            .rounded(radius_lg)
            .bg(secondary)
            .border_1()
            .border_color(hairline)
            .child(
                h_flex()
                    .flex_1()
                    .min_w(rems(13.))
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(
                        div()
                            .flex_1()
                            .min_w(rems(12.))
                            .max_w(rems(20.))
                            .debug_selector(|| "emulators-search".into())
                            .child(capsule_input(
                                &self.search,
                                Some(search_icon),
                                true,
                                true,
                                window,
                                cx,
                            )),
                    )
                    .child({
                        let active = self.installed_only && !self.attention_only;
                        let show_count = ready_systems > 0;
                        div()
                            .id("maker-filter-installed")
                            .debug_selector(|| "maker-filter-installed".into())
                            .keyboard_focusable(cx)
                            .cursor_pointer()
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .border_1()
                            .text_xs()
                            .when(active, |d| {
                                d.bg(primary.opacity(0.16))
                                    .border_color(primary.opacity(0.55))
                                    .text_color(active_primary_fg)
                                    .font_semibold()
                            })
                            .when(!active, |d| {
                                d.border_color(hairline)
                                    .text_color(muted)
                                    .font_medium()
                                    .hover(move |s| s.bg(hover).text_color(fg))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.installed_only = !this.installed_only;
                                this.attention_only = false;
                                cx.notify();
                            }))
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .child(t("manage.emulators.filter.installed"))
                                    .when(show_count, |r| {
                                        r.child(
                                            div()
                                                .px_1p5()
                                                .rounded_full()
                                                .text_xs()
                                                .font_semibold()
                                                .bg(fg.opacity(if active { 0.12 } else { 0.08 }))
                                                .child(ready_systems.to_string()),
                                        )
                                    }),
                            )
                    })
                    .when(systems_attention > 0, |row| {
                        let active = self.attention_only;
                        let count_s = systems_attention.to_string();
                        let label = if systems_attention == 1 {
                            t("manage.emulators.attention_one")
                        } else {
                            t_args("manage.emulators.attention_other", &[("count", &count_s)])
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
                                .bg(warning.opacity(if active { 0.24 } else { 0.12 }))
                                .border_color(if active {
                                    warning
                                } else {
                                    warning.opacity(0.38)
                                })
                                .text_color(warn_fg)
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
                    .when(!missing_emulators.is_empty(), |row| {
                        let count = missing_emulators.len();
                        row.child(
                            Button::new("emulators-install-missing")
                                .debug_selector(|| "emulators-install-missing".into())
                                .primary()
                                .xsmall()
                                .rounded(PILL)
                                .icon(IconName::Download)
                                .label(t_args(
                                    "manage.emulators.attention.install_missing",
                                    &[("count", &count.to_string())],
                                ))
                                .on_click(move |_, _, cx| {
                                    for (choice, eng_inst) in &missing_emulators {
                                        install_choice(choice, *eng_inst, cx);
                                    }
                                }),
                        )
                    }),
            )
            .child(h_flex().gap_1p5().flex_wrap().items_center().children(
                MakerFilter::ALL.into_iter().map(|filter| {
                    let active = self.maker_filter == filter && !self.attention_only;
                    div()
                        .id(ElementId::Name(filter.id().into()))
                        .debug_selector(move || filter.id().into())
                        .keyboard_focusable(cx)
                        .cursor_pointer()
                        .px_2p5()
                        .py_1()
                        .rounded_full()
                        .border_1()
                        .text_xs()
                        .when(active, |d| {
                            d.bg(primary.opacity(0.16))
                                .border_color(primary.opacity(0.55))
                                .text_color(active_primary_fg)
                                .font_semibold()
                        })
                        .when(!active, |d| {
                            d.border_color(hairline)
                                .text_color(muted)
                                .font_medium()
                                .hover(move |s| s.bg(hover).text_color(fg))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.maker_filter = filter;
                            this.attention_only = false;
                            cx.notify();
                        }))
                        .child(filter.label())
                }),
            ))
            .into_any_element()
    }
}
