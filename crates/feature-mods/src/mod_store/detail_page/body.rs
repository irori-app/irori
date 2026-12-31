//! Tab body renderers (Overview + README/gallery carousel, Versions &
//! Changelog, Dependencies, Gallery, Configuration) for the Mod Detail page.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_services_mods::ModRichBodyFormat;
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, art_img, divided_stack, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::surface;
use irori_ui::theme::UiColors;

use crate::common::{cap_btn, cap_btn_xs, muted_sm, muted_xs, row_between};

use super::super::{ModStoreSection, ui};
use super::{DetailLoad, ModDetailState, ModDetailTab};

impl ModStoreSection {
    pub(super) fn render_detail_tab_body(
        &self,
        detail: &ModDetailState,
        active_tab: ModDetailTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if active_tab == ModDetailTab::Configuration {
            return self.render_config_editor(window, cx);
        }
        let c = UiColors::of(cx);

        let card_shell = |cx: &Context<Self>| surface(cx).w_full();
        let summary_el = || {
            (!detail.card.summary.is_empty()).then(|| {
                div()
                    .text_sm()
                    .text_color(c.fg)
                    .child(SharedString::from(detail.card.summary.clone()))
            })
        };

        match &detail.load {
            DetailLoad::Loading => {
                let (pulse, soft) = (c.muted_bg.opacity(0.65), c.muted_bg.opacity(0.40));
                card_shell(cx)
                    .children(summary_el())
                    .child(div().w(rems(14.0)).h(rems(0.9)).rounded_sm().bg(pulse))
                    .child(div().w_full().h(rems(0.75)).rounded_sm().bg(soft))
                    .child(
                        div()
                            .w(rems(28.0))
                            .max_w_full()
                            .h(rems(0.75))
                            .rounded_sm()
                            .bg(soft),
                    )
                    .into_any_element()
            }
            DetailLoad::Failed => card_shell(cx)
                .children(summary_el())
                .child(muted_xs(t("manage.mod_store.detail.load_failed"), cx))
                .child(h_flex().child(cap_btn(
                    "mod-detail-retry",
                    CapsuleBtnVariant::Outline,
                    Some(IconName::RefreshCw),
                    t("manage.mod_store.workshop.retry"),
                    cx.listener(|this, _, w, cx| this.reload_detail_page(w, cx)),
                )))
                .into_any_element(),
            DetailLoad::Ready(loaded) => match active_tab {
                ModDetailTab::Overview => {
                    let mut box_el = card_shell(cx);
                    box_el = box_el.child(
                        div()
                            .text_sm()
                            .font_bold()
                            .child(t("manage.mod_store.detail.about")),
                    );
                    if loaded.gallery_urls.len() > 1
                        || loaded
                            .gallery_urls
                            .first()
                            .is_some_and(|url| Some(url) != detail.card.icon_url.as_ref())
                    {
                        box_el = box_el.child(self.render_gallery_carousel(
                            &loaded.gallery_urls,
                            detail.gallery_idx,
                            window,
                            cx,
                        ));
                    }
                    let body_text = if loaded.body.trim().is_empty() {
                        detail.card.summary.as_str()
                    } else {
                        loaded.body.as_str()
                    };
                    if body_text.trim().is_empty() {
                        box_el = box_el.child(muted_sm(t("manage.mod_store.no_description"), cx));
                    } else {
                        let key = format!("mod-detail-body:{}", detail.card.id);
                        let rich = match loaded.body_format {
                            ModRichBodyFormat::BbCode => {
                                irori_ui_dialogs::rich_text::rich_text_bbcode(
                                    key,
                                    body_text,
                                    Some(&self.images),
                                    cx,
                                )
                            }
                            ModRichBodyFormat::Markdown | ModRichBodyFormat::Html => {
                                irori_ui_dialogs::rich_text::rich_text_keyed(key, body_text)
                            }
                        };
                        box_el = box_el.child(div().w_full().min_w_0().child(rich));
                    }
                    box_el.into_any_element()
                }
                ModDetailTab::Versions => self.render_version_list(detail, loaded, cx),
                ModDetailTab::Dependencies => self.requirement_panel(loaded, cx),
                ModDetailTab::Gallery => {
                    let thumbs: Vec<_> = loaded
                        .gallery_urls
                        .iter()
                        .enumerate()
                        .map(|(ix, url)| {
                            let img = art_img(url, 480, false, cx);
                            ui::art_frame(img, IconName::Images, Size::Small, cx)
                                .id(ElementId::Name(format!("mod-gal-thumb-{ix}").into()))
                                .keyboard_focusable(cx)
                                .w_full()
                                .h(rems(9.5))
                                .border_color(if ix == detail.gallery_idx {
                                    c.primary
                                } else {
                                    c.hairline
                                })
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(d) = &mut this.detail_page {
                                        d.gallery_idx = ix;
                                        d.tab = ModDetailTab::Overview;
                                        cx.notify();
                                    }
                                }))
                        })
                        .collect();
                    card_shell(cx)
                        .child(
                            div()
                                .w_full()
                                .grid()
                                .grid_cols(2)
                                .gap_2p5()
                                .children(thumbs),
                        )
                        .into_any_element()
                }
                ModDetailTab::Configuration => unreachable!("handled before detail.load match"),
            },
        }
    }

    fn render_version_list(
        &self,
        detail: &ModDetailState,
        loaded: &irori_services_mods::ModStoreDetail,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let disabled = !self.selected_game_info().is_some_and(|g| g.is_installed)
            || self.is_selected_running(cx)
            || self.downloading_card_id.is_some();
        let mut box_el = surface(cx).w_full();
        if loaded.nexus_auth_required_for_files && loaded.versions.is_empty() {
            box_el = box_el.child(
                row_between()
                    .flex_wrap()
                    .gap_2()
                    .child(muted_xs(t("manage.mod_store.detail.nexus_files_hint"), cx))
                    .child(cap_btn(
                        "mod-detail-connect-nexus",
                        CapsuleBtnVariant::Outline,
                        Some(IconName::Link),
                        t("manage.mod_store.nexus.connect_short"),
                        cx.listener(|this, _, w, cx| {
                            this.open_nexus_connect_dialog(w, cx);
                        }),
                    )),
            );
        } else if loaded.versions.is_empty() {
            box_el = box_el.child(muted_xs(t("manage.mod_store.detail.no_versions"), cx));
        } else {
            let rows: Vec<AnyElement> = loaded
                .versions
                .iter()
                .enumerate()
                .map(|(ix, v)| {
                    let is_installing = detail.installing_version == Some(ix);
                    let entry_clone = v.clone();
                    let can_install = v.download_url.is_some() || v.file_id.is_some();
                    let meta_str = [
                        v.published_at.clone(),
                        v.size_bytes.map(irori_core::util::format_bytes),
                    ]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" · ");
                    row_between()
                        .flex_wrap()
                        .gap_2()
                        .py_2p5()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    h_flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .font_family(mono.clone())
                                                .child(SharedString::from(v.version.clone())),
                                        )
                                        .when(ix == 0, |r| {
                                            r.child(ui::tonal_badge(
                                                t("manage.mod_store.detail.latest"),
                                                c.primary,
                                                None,
                                                cx,
                                            ))
                                        })
                                        .when_some(v.file_name.clone(), |r, fname| {
                                            r.child(ui::neutral_badge(fname, None, true, cx))
                                        })
                                        .when_some(v.category.clone(), |r, cat| {
                                            r.child(ui::neutral_badge(cat, None, false, cx))
                                        }),
                                )
                                .when_some(v.notes.clone(), |col, note| {
                                    col.child(muted_xs(note, cx).line_clamp(2))
                                })
                                .when(!meta_str.is_empty(), |col| {
                                    col.child(muted_xs(meta_str, cx).font_family(mono.clone()))
                                }),
                        )
                        .when(can_install, |row| {
                            row.child(CapsuleBtn {
                                loading: is_installing,
                                disabled,
                                ..cap_btn_xs(
                                    ElementId::Name(format!("mod-ver-inst-{ix}").into()),
                                    CapsuleBtnVariant::Outline,
                                    Some(IconName::Download),
                                    t_args(
                                        "manage.mod_store.detail.install_version",
                                        &[("version", v.version.as_str())],
                                    ),
                                    cx.listener(move |this, _, w, cx| {
                                        this.install_detail_version(ix, entry_clone.clone(), w, cx);
                                    }),
                                )
                            })
                        })
                        .into_any_element()
                })
                .collect();
            box_el = box_el.child(divided_stack(rows, cx));
        }

        if let Some(cl) = loaded.changelog.as_deref().filter(|s| !s.trim().is_empty()) {
            let cl_key = format!("mod-detail-cl:{}", detail.card.id);
            box_el = box_el.child(
                v_flex()
                    .w_full()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(
                        div()
                            .text_xs()
                            .font_bold()
                            .text_color(c.fg)
                            .child(t("manage.mod_store.detail.changelog")),
                    )
                    .child(irori_ui_dialogs::rich_text::rich_text_keyed(cl_key, cl)),
            );
        }
        box_el.into_any_element()
    }

    fn render_gallery_carousel(
        &self,
        urls: &[String],
        current_idx: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let len = urls.len();
        let idx = current_idx.min(len.saturating_sub(1));
        let art = urls
            .get(idx)
            .and_then(|u| art_img(u, physical_width(rems(36.0), window).min(960), false, cx));

        let nav_btn =
            |id: &'static str, icon: IconName, target: usize, cx: &mut Context<Self>| CapsuleBtn {
                size: Size::XSmall,
                icon: Some(icon),
                on_click: Some(Box::new(cx.listener(move |this, _, _, cx| {
                    if let Some(d) = &mut this.detail_page {
                        d.gallery_idx = target;
                        cx.notify();
                    }
                }))),
                ..CapsuleBtn::new(id.into(), CapsuleBtnVariant::Outline)
            };

        ui::art_frame(art, IconName::Images, Size::Large, cx)
            .relative()
            .w_full()
            .h(rems(14.5))
            .when(len > 1, |el| {
                el.child(
                    h_flex()
                        .absolute()
                        .bottom_2()
                        .left_2()
                        .right_2()
                        .items_center()
                        .justify_between()
                        .child(nav_btn(
                            "mod-gal-prev",
                            IconName::ChevronLeft,
                            (idx + len - 1) % len,
                            cx,
                        ))
                        .child(ui::neutral_badge(
                            format!("{} / {len}", idx + 1),
                            None,
                            true,
                            cx,
                        ))
                        .child(nav_btn(
                            "mod-gal-next",
                            IconName::ChevronRight,
                            (idx + 1) % len,
                            cx,
                        )),
                )
            })
            .into_any_element()
    }
}

impl ModStoreSection {
    fn requirement_panel(
        &self,
        loaded: &irori_services_mods::ModStoreDetail,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        surface(cx)
            .w_full()
            .when(loaded.dependencies.is_empty(), |panel| {
                panel.child(muted_sm(t("manage.mod_store.groups.unknown"), cx))
            })
            .child(self.render_dependency_rows(&loaded.dependencies, "tab", cx))
            .children(
                loaded
                    .versions
                    .iter()
                    .filter(|v| {
                        v.category.as_deref().is_some_and(|c| {
                            c.eq_ignore_ascii_case("optional") || c.eq_ignore_ascii_case("patch")
                        }) || v.file_name.as_deref().is_some_and(|f| {
                            f.split(|c: char| !c.is_alphanumeric())
                                .any(|s| s.eq_ignore_ascii_case("patch"))
                        })
                    })
                    .filter_map(|v| v.file_name.clone())
                    .map(|name| muted_sm(name, cx)),
            )
            .child(cap_btn(
                "requirements-files",
                CapsuleBtnVariant::Outline,
                None,
                t("manage.mod_store.groups.patches"),
                cx.listener(|this, _, _, cx| {
                    if let Some(d) = &mut this.detail_page {
                        d.tab = ModDetailTab::Versions;
                        cx.notify();
                    }
                }),
            ))
            .into_any_element()
    }
}
