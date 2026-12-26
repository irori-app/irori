//! Unified right sidebar panel for the Mod Detail page (Status & Control,
//! Dependencies, and Metadata separated cleanly by `hairline` dividers).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, div,
};
use irori_services_mods::{ModDependencyRef, ModStoreAction, ModStoreCard, StoreModProviderKind};
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use crate::common::{cap_btn_xs, divided_list, muted_xs, row_between};

use super::super::{ModStoreSection, nexus_window, ui};
use super::{DetailLoad, ModDetailState};

impl ModStoreSection {
    pub(super) fn render_detail_sidebar(
        &self,
        detail: &ModDetailState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);

        let running = self.is_selected_running(cx);
        let card = &detail.card;
        let loaded = match &detail.load {
            DetailLoad::Ready(d) => Some(d.as_ref()),
            _ => None,
        };

        let mut sections: Vec<AnyElement> = Vec::new();

        let is_workshop = matches!(card.action, ModStoreAction::SteamWorkshopSubscribe { .. });

        if !is_workshop && let Some(mod_id) = card.installed_mod_id.clone() {
            let enabled = self
                .mods_view
                .as_ref()
                .and_then(|v| v.list.get(&mod_id))
                .is_none_or(|m| m.enabled);
            let (id_toggle, id_remove, mod_name) = (mod_id.clone(), mod_id, card.name.clone());

            sections.push(
                v_flex()
                    .w_full()
                    .gap_2p5()
                    .p_4()
                    .child(
                        row_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(c.fg)
                                    .child(t("manage.mod_store.detail.enabled")),
                            )
                            .child(
                                Switch::new("mod-detail-enable-switch")
                                    .checked(enabled)
                                    .disabled(running)
                                    .on_click(cx.listener(move |this, checked: &bool, w, cx| {
                                        this.set_mod_enabled(
                                            id_toggle.clone(),
                                            *checked,
                                            false,
                                            w,
                                            cx,
                                        );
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
                    )
                    .into_any_element(),
            );
        }

        if let Some(d) = loaded
            && !d.dependencies.is_empty()
        {
            sections.push(
                v_flex()
                    .w_full()
                    .gap_2p5()
                    .p_4()
                    .child(div().text_xs().font_bold().text_color(c.fg).child(t_args(
                        "manage.mod_store.detail.dependencies",
                        &[("count", &d.dependencies.len().to_string())],
                    )))
                    .child(
                        self.render_dependency_rows(
                            d.dependencies
                                .get(..d.dependencies.len().min(6))
                                .unwrap_or_default(),
                            "side",
                            cx,
                        ),
                    )
                    .into_any_element(),
            );
        }

        sections.extend(self.detail_metadata(detail, loaded, cx));
        if sections.is_empty() {
            return div().into_any_element();
        }

        divided_list(sections, cx)
    }

    fn detail_metadata(
        &self,
        detail: &ModDetailState,
        loaded: Option<&irori_services_mods::ModStoreDetail>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let c = UiColors::of(cx);
        let card = &detail.card;
        let mono = cx.theme().mono_font_family.clone();
        let meta_entries = [
            (
                t("manage.mod_store.detail.package"),
                loaded
                    .filter(|_| detail.technical_open)
                    .and_then(|d| d.package_id.as_ref()),
                true,
            ),
            (
                t("manage.mod_store.detail.license"),
                loaded.and_then(|d| d.license.as_ref()),
                false,
            ),
            (
                t("manage.mod_store.detail.published"),
                loaded.and_then(|d| d.published_at.as_ref()),
                false,
            ),
            (
                t("manage.mod_store.detail.updated"),
                loaded.and_then(|d| d.updated_at.as_ref()),
                false,
            ),
        ];

        let page_url = loaded
            .and_then(|d| d.page_url.clone())
            .or_else(|| card.page_url.clone());
        let source_url = loaded.and_then(|d| d.source_url.clone());

        let mut info_section = v_flex()
            .w_full()
            .gap_2()
            .p_4()
            .child(
                div()
                    .text_xs()
                    .font_bold()
                    .text_color(c.fg)
                    .child(t("manage.mod_store.detail.info")),
            )
            .children(
                meta_entries
                    .into_iter()
                    .filter_map(|(label, val, is_mono)| {
                        let value = SharedString::from(val?.clone());
                        Some(
                            row_between()
                                .gap_2()
                                .text_xs()
                                .child(div().flex_shrink_0().text_color(c.muted).child(label))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .font_medium()
                                        .text_color(c.fg)
                                        .when(is_mono, |el| el.font_family(mono.clone()))
                                        .child(value),
                                ),
                        )
                    }),
            );

        if page_url.is_some() || source_url.is_some() {
            let link_btn = |id: &'static str, label: SharedString| {
                Button::new(id)
                    .outline()
                    .small()
                    .w_full()
                    .rounded_full()
                    .icon(IconName::ExternalLink)
                    .label(label)
            };
            let mut links = v_flex().w_full().gap_1p5().pt_1();
            if let Some(url) = page_url {
                let is_nexus = card.provider == StoreModProviderKind::Nexus;
                let sec = cx.entity().downgrade();
                links = links.child(
                    link_btn(
                        "mod-detail-view-page",
                        t_args(
                            "manage.mod_store.detail.view_on",
                            &[("provider", card.provider.label())],
                        ),
                    )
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
                    link_btn(
                        "mod-detail-source-code",
                        t("manage.mod_store.detail.source_code"),
                    )
                    .on_click(move |_, _, cx| {
                        if let Some(valid) = irori_ui::web_url(&src_url) {
                            cx.open_url(&valid);
                        }
                    }),
                );
            }
            info_section = info_section.child(links);
        }

        if loaded.is_some_and(|d| d.package_id.is_some()) {
            info_section = info_section.child(cap_btn_xs(
                "detail-technical",
                CapsuleBtnVariant::Outline,
                Some(if detail.technical_open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                }),
                t("manage.mod_store.detail.technical"),
                cx.listener(|this, _, _, cx| {
                    if let Some(page) = &mut this.detail_page {
                        page.technical_open = !page.technical_open;
                        cx.notify();
                    }
                }),
            ));
        }
        if loaded.is_some_and(|d| {
            d.package_id.is_some()
                || d.license.is_some()
                || d.updated_at.is_some()
                || d.published_at.is_some()
                || d.source_url.is_some()
                || d.page_url.is_some()
        }) || card.page_url.is_some()
        {
            return Some(info_section.into_any_element());
        }
        None
    }
    pub(super) fn render_dependency_rows(
        &self,
        deps: &[ModDependencyRef],
        scope: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let disabled = !self.selected_game_info().is_some_and(|g| g.is_installed)
            || self.is_selected_running(cx)
            || self.downloading_card_id.is_some();

        v_flex()
            .w_full()
            .gap_2()
            .children(deps.iter().enumerate().map(|(ix, dep)| {
                let status_el: AnyElement = if let Some(ver) = &dep.installed_version {
                    let clean_ver = ver.trim_start_matches(['v', 'V']);
                    let label = if clean_ver.is_empty() {
                        t("manage.mod_store.installed_badge")
                    } else {
                        SharedString::from(format!("v{clean_ver}"))
                    };
                    ui::tonal_badge(label, c.success, Some(IconName::Check), cx).into_any_element()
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
                    CapsuleBtn {
                        disabled,
                        ..cap_btn_xs(
                            ElementId::Name(format!("mod-dep-inst-{scope}-{ix}").into()),
                            CapsuleBtnVariant::Outline,
                            None,
                            t("manage.mod_store.install"),
                            cx.listener(move |this, _, w, cx| {
                                this.download_card(dep_card.clone(), w, cx);
                            }),
                        )
                    }
                    .into_any_element()
                } else {
                    ui::tonal_badge(t("manage.mod_store.detail.missing"), c.warning, None, cx)
                        .into_any_element()
                };

                row_between()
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
                                    .text_color(c.fg)
                                    .truncate()
                                    .child(SharedString::from(dep.name.clone())),
                            )
                            .when_some(dep.version_req.clone(), |col, req| {
                                col.child(muted_xs(
                                    t_args(
                                        "manage.mod_store.detail.req_version",
                                        &[("version", req.as_str())],
                                    ),
                                    cx,
                                ))
                            }),
                    )
                    .child(status_el)
            }))
            .into_any_element()
    }
}
