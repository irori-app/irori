//! Obtainium-style unified emulator catalog view (`Catalog` tab on
//! [`EmulatorsView`]): scannable 3-zone rows grouped by Updates / Installed /
//! Available, filter pills, manual check button, protection shield tooltip,
//! one-click Install/Update/Open, and per-emulator channel/rollback/portable
//! overflow actions.

mod menu;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_engines::catalog_sources::CatalogOrigin;
use irori_engines::{Host, ReleaseChannel, systems};
use irori_services::EngineStatus;
use irori_ui::components::EmptyState;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, caption, legible};
use irori_ui::surface::hairline_color;

use super::EmulatorsView;
use super::open::{self, open_engine};
use super::ops::{InstallTarget, cancel_install, engine_key, start_install};
use super::ui::{
    can_install_engine, channel_label, neutral_pill, protection_tooltip, render_op, semantic_pill,
};
use crate::common::{PILL, capsule_input, muted_xs, plain_tooltip, tonal_pill_surface};
use menu::build_catalog_row_menu;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CatalogFilter {
    All,
    Installed,
    Updates,
    Custom,
}

impl CatalogFilter {
    pub(super) const ALL: [Self; 4] = [Self::All, Self::Installed, Self::Updates, Self::Custom];

    fn id(self) -> &'static str {
        match self {
            Self::All => "catalog-filter-all",
            Self::Installed => "catalog-filter-installed",
            Self::Updates => "catalog-filter-updates",
            Self::Custom => "catalog-filter-custom",
        }
    }

    fn label(self) -> SharedString {
        match self {
            Self::All => t("manage.emulators.filter.all"),
            Self::Installed => t("manage.emulators.filter.installed"),
            Self::Updates => t("manage.emulators.catalog.filter.updates"),
            Self::Custom => t("manage.emulators.catalog.filter.custom"),
        }
    }
}

fn short_systems_line(ids: &[String]) -> String {
    let names: Vec<String> = ids
        .iter()
        .take(4)
        .map(|id| {
            systems::get(id)
                .map(|s| s.short.clone())
                .unwrap_or_else(|| id.to_uppercase())
        })
        .collect();
    let extra = ids.len().saturating_sub(names.len());
    if extra > 0 {
        format!("{} +{extra}", names.join(" · "))
    } else {
        names.join(" · ")
    }
}

fn short_folder_tail(path: &std::path::Path) -> String {
    match path.file_name().and_then(|n| n.to_str()) {
        Some(name) if !name.is_empty() => format!("…/{name}"),
        _ => path.display().to_string(),
    }
}

impl EmulatorsView {
    pub(super) fn render_catalog_toolbar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (radius_lg, secondary, muted, primary, info, fg) = (
            theme.radius_lg,
            theme.secondary,
            theme.muted_foreground,
            theme.primary,
            theme.info,
            theme.foreground,
        );
        let hairline = hairline_color(cx);
        let statuses = self.statuses.as_deref().unwrap_or(&[]);
        let installed_count = statuses.iter().filter(|s| s.is_installed()).count();
        let updates_count = statuses
            .iter()
            .filter(|s| self.latest_update(s).is_some())
            .count();
        let custom_count = statuses
            .iter()
            .filter(|s| s.origin != CatalogOrigin::Official || s.external_portable.is_some())
            .count();

        let search_icon = Icon::new(IconName::Search)
            .xsmall()
            .flex_shrink_0()
            .text_color(muted)
            .into_any_element();

        let filter_pills = CatalogFilter::ALL.into_iter().map(|filter| {
            let active = self.catalog_filter == filter;
            let count = match filter {
                CatalogFilter::All => 0,
                CatalogFilter::Installed => installed_count,
                CatalogFilter::Updates => updates_count,
                CatalogFilter::Custom => custom_count,
            };
            let tone = if filter == CatalogFilter::Updates {
                info
            } else {
                primary
            };
            tonal_pill_surface(ElementId::Name(filter.id().into()), active, tone, cx)
                .debug_selector(move || filter.id().into())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.catalog_filter = filter;
                    cx.notify();
                }))
                .child(filter.label())
                .when(count > 0, |row| {
                    row.child(
                        div()
                            .px_1p5()
                            .rounded_full()
                            .text_xs()
                            .font_semibold()
                            .bg(fg.opacity(if active { 0.14 } else { 0.08 }))
                            .child(count.to_string()),
                    )
                })
        });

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
                            .debug_selector(|| "catalog-search".into())
                            .child(capsule_input(
                                &self.search,
                                Some(search_icon),
                                true,
                                true,
                                window,
                                cx,
                            )),
                    )
                    .children(filter_pills),
            )
            .child(
                Button::new("catalog-check-updates")
                    .debug_selector(|| "catalog-check-updates".into())
                    .outline()
                    .small()
                    .compact()
                    .rounded(PILL)
                    .icon(IconName::RefreshCw)
                    .loading(self.checking_updates)
                    .tooltip(t("manage.emulators.catalog.check_updates"))
                    .accessibility_label(t("manage.emulators.catalog.check_updates"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.check_for_updates(window, cx);
                    })),
            )
            .into_any_element()
    }

    pub(super) fn render_catalog_body(
        &self,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(statuses) = self.statuses.as_ref() else {
            return h_flex()
                .w_full()
                .py_12()
                .justify_center()
                .child(Spinner::new())
                .into_any_element();
        };
        let query = self.query(cx);
        let host = Host::current();
        let has_fp = irori_engines::flatpak::is_available();

        let mut filtered: Vec<&EngineStatus> = statuses
            .iter()
            .filter(|st| {
                let has_upd = self.latest_update(st).is_some();
                let is_custom =
                    st.origin != CatalogOrigin::Official || st.external_portable.is_some();
                let pass_filter = match self.catalog_filter {
                    CatalogFilter::All => true,
                    CatalogFilter::Installed => st.is_installed(),
                    CatalogFilter::Updates => has_upd,
                    CatalogFilter::Custom => is_custom,
                };
                if !pass_filter {
                    return false;
                }
                if query.is_empty() {
                    return true;
                }
                st.manifest.name.to_lowercase().contains(&query)
                    || st.manifest.id.to_lowercase().contains(&query)
                    || st.manifest.systems.iter().any(|sys_id| {
                        sys_id.to_lowercase().contains(&query)
                            || systems::get(sys_id).is_some_and(|s| {
                                s.name.to_lowercase().contains(&query)
                                    || s.short.to_lowercase().contains(&query)
                            })
                    })
            })
            .collect();

        filtered.sort_by(|a, b| {
            let rank = |s: &EngineStatus| -> u8 {
                if self.latest_update(s).is_some() {
                    0
                } else if s.is_installed() {
                    1
                } else {
                    2
                }
            };
            rank(a).cmp(&rank(b)).then_with(|| {
                a.manifest
                    .name
                    .to_lowercase()
                    .cmp(&b.manifest.name.to_lowercase())
            })
        });

        if filtered.is_empty() {
            return EmptyState::new(IconName::SearchX, t("manage.emulators.catalog.empty"))
                .into_any_element();
        }

        let group_sections = self.catalog_filter == CatalogFilter::All && query.is_empty();
        if !group_sections {
            return v_flex()
                .w_full()
                .gap_2()
                .debug_selector(|| "catalog-rows".into())
                .children(
                    filtered
                        .into_iter()
                        .enumerate()
                        .map(|(ix, st)| self.render_catalog_row(ix, st, host, has_fp, cx)),
                )
                .into_any_element();
        }

        let mut updates = Vec::new();
        let mut installed = Vec::new();
        let mut available = Vec::new();
        for st in filtered {
            if self.latest_update(st).is_some() {
                updates.push(st);
            } else if st.is_installed() {
                installed.push(st);
            } else {
                available.push(st);
            }
        }

        let mut col = v_flex()
            .w_full()
            .gap_5()
            .debug_selector(|| "catalog-rows".into());
        let mut ix = 0usize;
        let sections = [
            (
                t_args(
                    "manage.emulators.catalog.section.updates",
                    &[("count", &updates.len().to_string())],
                ),
                updates,
            ),
            (
                t_args(
                    "manage.emulators.catalog.section.installed",
                    &[("count", &installed.len().to_string())],
                ),
                installed,
            ),
            (
                t_args(
                    "manage.emulators.catalog.section.available",
                    &[("count", &available.len().to_string())],
                ),
                available,
            ),
        ];
        for (heading, list) in sections {
            if list.is_empty() {
                continue;
            }
            let mut rows = Vec::with_capacity(list.len());
            for st in list {
                rows.push(self.render_catalog_row(ix, st, host, has_fp, cx));
                ix += 1;
            }
            col = col.child(
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(caption(heading, cx))
                    .child(v_flex().w_full().gap_2().children(rows)),
            );
        }
        col.into_any_element()
    }

    fn render_catalog_row_identity(st: &EngineStatus, has_update: bool, cx: &App) -> AnyElement {
        let m = &st.manifest;
        let theme = cx.theme();
        let (fg, muted, success, info, warning) = (
            theme.foreground,
            theme.muted_foreground,
            theme.success,
            theme.info,
            theme.warning,
        );
        let systems_text = short_systems_line(&m.systems);
        let status_dot = if has_update {
            info
        } else if st.is_installed() {
            success
        } else {
            muted.opacity(0.4)
        };
        let mut title_row = h_flex().gap_1p5().items_center().flex_wrap().child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(fg)
                .child(m.name.clone()),
        );
        if st.effective_channel != ReleaseChannel::Stable {
            title_row =
                title_row.child(semantic_pill(channel_label(st.effective_channel), info, cx));
        }
        if st.external_portable.is_some() {
            title_row =
                title_row.child(neutral_pill(t("manage.emulators.catalog.tag.external"), cx));
        }
        if st.effective_track_only {
            title_row = title_row.child(semantic_pill(
                t("manage.emulators.catalog.tag.track_only"),
                warning,
                cx,
            ));
        }
        match &st.origin {
            CatalogOrigin::Subscribed { name, .. } => {
                title_row = title_row.child(neutral_pill(name.clone(), cx));
            }
            CatalogOrigin::Custom => {
                title_row = title_row.child(neutral_pill(
                    t("manage.emulators.catalog.filter.custom"),
                    cx,
                ));
            }
            CatalogOrigin::Official | CatalogOrigin::LocalOverride => {}
        }
        h_flex()
            .flex_1()
            .min_w(rems(12.))
            .gap_2p5()
            .items_center()
            .child(
                div()
                    .size(rems(0.5))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(status_dot),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(title_row)
                    .when(!systems_text.is_empty(), |col| {
                        col.child(muted_xs(systems_text, cx).truncate())
                    }),
            )
            .into_any_element()
    }

    fn render_catalog_row_meta(
        &self,
        ix: usize,
        st: &EngineStatus,
        update: Option<&irori_engines::releases::Release>,
        host: Host,
        cx: &App,
    ) -> AnyElement {
        let m = &st.manifest;
        let theme = cx.theme();
        let (secondary, bg, muted, success, info, mono) = (
            theme.secondary,
            theme.background,
            theme.muted_foreground,
            theme.success,
            theme.info,
            theme.mono_font_family.clone(),
        );
        let info_fg = legible(info, &[secondary, bg], TEXT_CONTRAST, cx);
        let success_fg = legible(success, &[secondary, bg], TEXT_CONTRAST, cx);
        let shield_tip = protection_tooltip(st, &self.releases, host);
        let version_text: Option<(String, bool)> = if let Some(rel) = update {
            let have = st.tracked_version().unwrap_or("?");
            Some((format!("{have} → {}", rel.version), true))
        } else if let Some(ver) = st.tracked_version() {
            Some((ver.to_string(), false))
        } else {
            self.releases
                .get(&m.id)
                .and_then(|l| l.first())
                .map(|r| (r.version.clone(), false))
        };
        h_flex()
            .gap_2()
            .items_center()
            .flex_shrink_0()
            .when_some(version_text, |row, (ver, is_upd)| {
                row.child(
                    div()
                        .text_xs()
                        .font_family(mono.clone())
                        .when(is_upd, |d| d.font_semibold().text_color(info_fg))
                        .when(!is_upd, |d| d.text_color(muted))
                        .child(ver),
                )
            })
            .when_some(shield_tip, |row, tip| {
                let id = ElementId::Name(format!("cat-shield-{ix}").into());
                row.child(
                    div()
                        .id(id)
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(rems(1.4))
                        .rounded_full()
                        .tooltip(move |w, cx| plain_tooltip(tip.clone(), w, cx))
                        .child(
                            Icon::new(IconName::ShieldCheck)
                                .xsmall()
                                .text_color(success_fg),
                        ),
                )
            })
            .when_some(st.external_portable.as_ref(), |row, ext| {
                let full_tip: SharedString = ext.dir.display().to_string().into();
                row.child(
                    div()
                        .id(ElementId::Name(format!("cat-extdir-{ix}").into()))
                        .text_xs()
                        .font_family(mono.clone())
                        .text_color(muted)
                        .tooltip(move |w, cx| plain_tooltip(full_tip.clone(), w, cx))
                        .child(short_folder_tail(&ext.dir)),
                )
            })
            .into_any_element()
    }

    fn render_catalog_row(
        &self,
        ix: usize,
        st: &EngineStatus,
        host: Host,
        has_fp: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let m = &st.manifest;
        let theme = cx.theme();
        let (radius, secondary, primary, info) =
            (theme.radius, theme.secondary, theme.primary, theme.info);
        let hairline = hairline_color(cx);
        let update = self.latest_update(st);
        let is_installed = st.is_installed();
        let can_dl = can_install_engine(m, host, has_fp);
        let op_key = engine_key(&m.id);
        let running_op = self.ops.read(cx).running.get(&op_key).map(|o| o.snapshot());
        let opening = open::openable(cx).read(cx).opening.contains(&m.id);

        let left_zone = Self::render_catalog_row_identity(st, update.is_some(), cx);
        let meta_zone = self.render_catalog_row_meta(ix, st, update.as_ref(), host, cx);

        // Zone 3: Single primary action + overflow menu
        let view_weak = cx.entity().downgrade();
        let st_menu = st.clone();
        let primary_action: AnyElement = if let Some(live) = running_op {
            let cancel_k = op_key.clone();
            h_flex()
                .gap_1p5()
                .items_center()
                .child(render_op(&live, cx))
                .child(
                    Button::new(ElementId::Name(format!("cat-cancel-{ix}").into()))
                        .ghost()
                        .small()
                        .rounded(PILL)
                        .label(t("manage.emulators.cancel"))
                        .on_click(move |_, _, cx| cancel_install(&cancel_k, cx)),
                )
                .into_any_element()
        } else if let Some(rel) = update.clone().filter(|_| !st.effective_track_only) {
            let id = m.id.clone();
            let is_external = st.external_portable.is_some() && st.newest_managed().is_none();
            Button::new(ElementId::Name(format!("cat-update-{ix}").into()))
                .debug_selector(move || format!("catalog-update-{}", id))
                .primary()
                .small()
                .rounded(PILL)
                .icon(IconName::RefreshCw)
                .label(t("manage.emulators.platform.update"))
                .on_click(cx.listener({
                    let id = m.id.clone();
                    move |this, _, window, cx| {
                        let target = if is_external {
                            InstallTarget::ExternalPortable {
                                id: id.clone(),
                                release: Some(rel.clone()),
                            }
                        } else {
                            InstallTarget::Engine {
                                id: id.clone(),
                                release: Some(rel.clone()),
                                make_default: true,
                            }
                        };
                        start_install(target, cx);
                        this.ensure_ticker(window, cx);
                    }
                }))
                .into_any_element()
        } else if is_installed && irori_engines::open::can_open(m) {
            let (id, name) = (m.id.clone(), SharedString::from(m.name.clone()));
            Button::new(ElementId::Name(format!("cat-open-{ix}").into()))
                .outline()
                .small()
                .rounded(PILL)
                .icon(IconName::Play)
                .label(t("manage.emulators.open.button"))
                .loading(opening)
                .on_click(move |_, w, cx| open_engine(id.clone(), name.clone(), w, cx))
                .into_any_element()
        } else if can_dl && !st.effective_track_only {
            let id = m.id.clone();
            Button::new(ElementId::Name(format!("cat-install-{ix}").into()))
                .debug_selector(move || format!("catalog-install-{}", id))
                .outline()
                .small()
                .rounded(PILL)
                .icon(IconName::Download)
                .label(t("manage.emulators.install"))
                .on_click(cx.listener({
                    let id = m.id.clone();
                    move |this, _, window, cx| {
                        start_install(
                            InstallTarget::Engine {
                                id: id.clone(),
                                release: None,
                                make_default: true,
                            },
                            cx,
                        );
                        this.ensure_ticker(window, cx);
                    }
                }))
                .into_any_element()
        } else if !m.homepage.is_empty() {
            let url = m.homepage.clone();
            Button::new(ElementId::Name(format!("cat-site-{ix}").into()))
                .ghost()
                .small()
                .rounded(PILL)
                .icon(IconName::ExternalLink)
                .label(t("manage.emulators.homepage"))
                .on_click(move |_, _, cx| cx.open_url(&url))
                .into_any_element()
        } else {
            div().into_any_element()
        };

        let more_btn = Button::new(ElementId::Name(format!("cat-more-{ix}").into()))
            .debug_selector({
                let id = m.id.clone();
                move || format!("catalog-more-{id}")
            })
            .ghost()
            .small()
            .compact()
            .rounded(PILL)
            .icon(IconName::Ellipsis)
            .accessibility_label(t("manage.emulators.more"))
            .dropdown_menu(move |menu, _, _| {
                build_catalog_row_menu(menu, &st_menu, &view_weak, host)
            });

        let row_border = if update.is_some() {
            info.opacity(0.4)
        } else if is_installed {
            primary.opacity(0.0).blend(hairline)
        } else {
            hairline
        };

        h_flex()
            .id(ElementId::Name(format!("catalog-row-{}", m.id).into()))
            .debug_selector({
                let id = m.id.clone();
                move || format!("catalog-row-{id}")
            })
            .w_full()
            .px_3p5()
            .py_2p5()
            .gap_3()
            .flex_wrap()
            .items_center()
            .justify_between()
            .rounded(radius)
            .bg(secondary)
            .border_1()
            .border_color(row_border)
            .child(left_zone)
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .flex_shrink_0()
                    .child(meta_zone)
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(primary_action)
                            .child(more_btn),
                    ),
            )
            .into_any_element()
    }
}
