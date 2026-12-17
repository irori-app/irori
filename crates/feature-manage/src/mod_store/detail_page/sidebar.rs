//! Unified right sidebar panel for the Mod Detail page (Status & Control,
//! Dependencies, and Metadata separated cleanly by `hairline` dividers).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, div,
};
use irori_services::{ModDependencyRef, ModStoreAction, ModStoreCard, StoreModProviderKind};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;
use irori_ui::{backend, run};

use super::super::{ModStoreSection, nexus_window, ui};
use super::{DetailLoad, ModDetailState};

impl ModStoreSection {
    pub(super) fn render_detail_sidebar(
        &self,
        detail: &ModDetailState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (fg, muted, radius_lg, secondary, mono) = {
            let theme = cx.theme();
            (
                theme.foreground,
                theme.muted_foreground,
                theme.radius_lg,
                theme.secondary,
                theme.mono_font_family.clone(),
            )
        };
        let hairline = hairline_color(cx);
        let running = self.is_selected_running(cx);
        let card = &detail.card;
        let loaded = match &detail.load {
            DetailLoad::Ready(d) => Some(d.as_ref()),
            _ => None,
        };

        let mut panel = v_flex()
            .w_full()
            .rounded(radius_lg)
            .bg(secondary)
            .border_1()
            .border_color(hairline)
            .overflow_hidden();

        let mut has_prev_section = false;

        let is_workshop = matches!(card.action, ModStoreAction::SteamWorkshopSubscribe { .. });

        // 1. Status & Control (when installed; Workshop items live outside ModLibrary
        // and expose Unsubscribe in the detail header instead).
        if !is_workshop && let Some(mod_id) = card.installed_mod_id.clone() {
            let enabled = self
                .mods_view
                .as_ref()
                .and_then(|v| v.list.get(&mod_id))
                .is_none_or(|m| m.enabled);
            let id_toggle = mod_id.clone();
            let id_remove = mod_id.clone();
            let mod_name = card.name.clone();

            panel = panel.child(
                v_flex()
                    .w_full()
                    .gap_2p5()
                    .p_4()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(fg)
                                    .child(t("manage.mod_store.detail.enabled")),
                            )
                            .child(
                                Switch::new("mod-detail-enable-switch")
                                    .checked(enabled)
                                    .disabled(running)
                                    .on_click(cx.listener(move |this, checked: &bool, w, cx| {
                                        let Some(gid) = this.selected_game.clone() else {
                                            return;
                                        };
                                        let b = backend(cx).clone();
                                        let mid = id_toggle.clone();
                                        let on = *checked;
                                        let gid_check = gid.clone();
                                        let task = run(cx, async move {
                                            b.set_mod_enabled(&gid, &mid, on).await
                                        });
                                        cx.spawn_in(w, async move |this, cx| {
                                            let res = task.await;
                                            let _ = this.update_in(cx, |this, w, cx| match res {
                                                Ok(()) => {
                                                    if this.selected_game.as_ref()
                                                        == Some(&gid_check)
                                                    {
                                                        this.load_installed(w, cx);
                                                    }
                                                }
                                                Err(e) => ui::push_error_toast(&e, w, cx),
                                            });
                                        })
                                        .detach();
                                    })),
                            ),
                    )
                    .child(
                        Button::new("mod-detail-remove")
                            .danger()
                            .outline()
                            .small()
                            .w_full()
                            .rounded_full()
                            .icon(IconName::Trash)
                            .disabled(running)
                            .label(t("manage.mod_store.remove"))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.request_remove_mod(id_remove.clone(), mod_name.clone(), w, cx);
                            })),
                    ),
            );
            has_prev_section = true;
        }

        // 2. Dependencies summary
        if let Some(d) = loaded
            && !d.dependencies.is_empty()
        {
            let count = d.dependencies.len();
            panel = panel.child(
                v_flex()
                    .w_full()
                    .gap_2p5()
                    .p_4()
                    .when(has_prev_section, |el| {
                        el.border_t_1().border_color(hairline)
                    })
                    .child(div().text_xs().font_bold().text_color(fg).child(t_args(
                        "manage.mod_store.detail.dependencies",
                        &[("count", &count.to_string())],
                    )))
                    .child(
                        self.render_dependency_rows(
                            d.dependencies
                                .get(..d.dependencies.len().min(6))
                                .unwrap_or_default(),
                            "side",
                            cx,
                        ),
                    ),
            );
            has_prev_section = true;
        }

        // 3. Details (non-duplicated metadata + external links)
        let mut info_rows: Vec<(SharedString, SharedString, bool)> = Vec::new();
        if let Some(pkg) = loaded.and_then(|d| d.package_id.as_ref()) {
            info_rows.push((
                t("manage.mod_store.detail.package"),
                SharedString::from(pkg.clone()),
                true,
            ));
        }
        if let Some(lic) = loaded.and_then(|d| d.license.as_ref()) {
            info_rows.push((
                t("manage.mod_store.detail.license"),
                SharedString::from(lic.clone()),
                false,
            ));
        }
        if let Some(pub_at) = loaded.and_then(|d| d.published_at.as_ref()) {
            info_rows.push((
                t("manage.mod_store.detail.published"),
                SharedString::from(pub_at.clone()),
                false,
            ));
        }
        if let Some(upd_at) = loaded.and_then(|d| d.updated_at.as_ref()) {
            info_rows.push((
                t("manage.mod_store.detail.updated"),
                SharedString::from(upd_at.clone()),
                false,
            ));
        }

        let page_url = loaded
            .and_then(|d| d.page_url.clone())
            .or_else(|| card.page_url.clone());
        let source_url = loaded.and_then(|d| d.source_url.clone());

        let mut info_section = v_flex()
            .w_full()
            .gap_2()
            .p_4()
            .when(has_prev_section, |el| {
                el.border_t_1().border_color(hairline)
            })
            .child(
                div()
                    .text_xs()
                    .font_bold()
                    .text_color(fg)
                    .child(t("manage.mod_store.detail.info")),
            );

        for (label, value, is_mono) in info_rows {
            info_section = info_section.child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .text_xs()
                    .child(div().flex_shrink_0().text_color(muted).child(label))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_medium()
                            .text_color(fg)
                            .when(is_mono, |el| el.font_family(mono.clone()))
                            .child(value),
                    ),
            );
        }

        if page_url.is_some() || source_url.is_some() {
            let mut links = v_flex().w_full().gap_1p5().pt_1();
            if let Some(url) = page_url {
                let is_nexus = card.provider == StoreModProviderKind::Nexus;
                let provider_label = card.provider.label();
                let sec = cx.entity().downgrade();
                links = links.child(
                    Button::new("mod-detail-view-page")
                        .outline()
                        .small()
                        .w_full()
                        .rounded_full()
                        .icon(IconName::ExternalLink)
                        .label(t_args(
                            "manage.mod_store.detail.view_on",
                            &[("provider", provider_label)],
                        ))
                        .on_click(move |_, w, cx| {
                            if is_nexus
                                && nexus_window::open_nexus_page(url.clone(), sec.clone(), w, cx)
                            {
                                return;
                            }
                            if let Some(valid) = irori_ui::web_url(&url) {
                                cx.open_url(&valid);
                            }
                        }),
                );
            }
            if let Some(src_url) = source_url {
                links = links.child(
                    Button::new("mod-detail-source-code")
                        .outline()
                        .small()
                        .w_full()
                        .rounded_full()
                        .icon(IconName::ExternalLink)
                        .label(t("manage.mod_store.detail.source_code"))
                        .on_click(move |_, _, cx| {
                            if let Some(valid) = irori_ui::web_url(&src_url) {
                                cx.open_url(&valid);
                            }
                        }),
                );
            }
            info_section = info_section.child(links);
        }

        panel.child(info_section).into_any_element()
    }

    pub(super) fn render_dependency_rows(
        &self,
        deps: &[ModDependencyRef],
        scope: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let running = self.is_selected_running(cx);
        let game_installed = self.selected_game_info().is_some_and(|g| g.is_installed);
        let any_busy = self.downloading_card_id.is_some();

        let mut col = v_flex().w_full().gap_2();
        for (ix, dep) in deps.iter().enumerate() {
            let status_el: AnyElement = if let Some(ver) = &dep.installed_version {
                let clean_ver = ver.trim_start_matches(['v', 'V']);
                let label = if clean_ver.is_empty() {
                    t("manage.mod_store.installed_badge")
                } else {
                    SharedString::from(format!("v{clean_ver}"))
                };
                ui::tonal_badge(label, theme.success, Some(IconName::Check), cx).into_any_element()
            } else if let Some(action) = dep.action.clone() {
                let dep_card = ModStoreCard {
                    id: format!("dep-{scope}-{ix}-{}", dep.name),
                    provider: StoreModProviderKind::Thunderstore,
                    name: dep.name.clone(),
                    author: dep.author.clone().unwrap_or_default(),
                    version: dep.version_req.clone(),
                    summary: String::new(),
                    icon_url: None,
                    page_url: None,
                    downloads: 0,
                    likes: 0,
                    updated_at: None,
                    categories: Vec::new(),
                    dependencies: Vec::new(),
                    installed_mod_id: None,
                    installed_version: None,
                    has_update: false,
                    action,
                };
                Button::new(ElementId::Name(format!("mod-dep-inst-{scope}-{ix}").into()))
                    .outline()
                    .xsmall()
                    .rounded_full()
                    .disabled(!game_installed || running || any_busy)
                    .label(t("manage.mod_store.install"))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.download_card(dep_card.clone(), w, cx);
                    }))
                    .into_any_element()
            } else {
                ui::tonal_badge(
                    t("manage.mod_store.detail.missing"),
                    theme.warning,
                    None,
                    cx,
                )
                .into_any_element()
            };

            col = col.child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(fg)
                                    .truncate()
                                    .child(SharedString::from(dep.name.clone())),
                            )
                            .when_some(dep.version_req.clone(), |c, req| {
                                c.child(div().text_xs().text_color(muted).truncate().child(t_args(
                                    "manage.mod_store.detail.req_version",
                                    &[("version", req.as_str())],
                                )))
                            }),
                    )
                    .child(status_el),
            );
        }
        col.into_any_element()
    }
}
