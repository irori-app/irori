//! Tab body renderers (Overview + README/gallery carousel, Versions &
//! Changelog, Dependencies, Gallery, Configuration) for the Mod Detail page.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement as _, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, rems,
};
use irori_services::ModRichBodyFormat;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::hairline_color;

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
        let (fg, muted, muted_bg, radius, radius_lg, secondary, primary, mono) = {
            let theme = cx.theme();
            (
                theme.foreground,
                theme.muted_foreground,
                theme.muted,
                theme.radius,
                theme.radius_lg,
                theme.secondary,
                theme.primary,
                theme.mono_font_family.clone(),
            )
        };
        let hairline = hairline_color(cx);
        let card_shell = || {
            v_flex()
                .w_full()
                .gap_3()
                .p_4()
                .rounded(radius_lg)
                .bg(secondary)
                .border_1()
                .border_color(hairline)
        };

        if active_tab == ModDetailTab::Configuration {
            return self.render_config_editor(window, cx);
        }

        match &detail.load {
            DetailLoad::Loading => {
                let pulse = muted_bg.opacity(0.65);
                let pulse_soft = muted_bg.opacity(0.40);
                let mut box_el = card_shell();
                if !detail.card.summary.is_empty() {
                    box_el = box_el.child(
                        div()
                            .text_sm()
                            .text_color(fg)
                            .child(SharedString::from(detail.card.summary.clone())),
                    );
                }
                box_el
                    .child(div().w(rems(14.0)).h(rems(0.9)).rounded_sm().bg(pulse))
                    .child(div().w_full().h(rems(0.75)).rounded_sm().bg(pulse_soft))
                    .child(
                        div()
                            .w(rems(28.0))
                            .max_w_full()
                            .h(rems(0.75))
                            .rounded_sm()
                            .bg(pulse_soft),
                    )
                    .into_any_element()
            }
            DetailLoad::Failed => {
                let mut box_el = card_shell();
                if !detail.card.summary.is_empty() {
                    box_el = box_el.child(
                        div()
                            .text_sm()
                            .text_color(fg)
                            .child(SharedString::from(detail.card.summary.clone())),
                    );
                }
                box_el
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("manage.mod_store.detail.load_failed")),
                    )
                    .into_any_element()
            }
            DetailLoad::Ready(loaded) => match active_tab {
                ModDetailTab::Overview => {
                    let mut box_el = card_shell();
                    if loaded.gallery_urls.len() > 1 {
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
                        box_el = box_el.child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child(t("manage.mod_store.no_description")),
                        );
                    } else {
                        let key = format!("mod-detail-body:{}", detail.card.id);
                        let rich = match loaded.body_format {
                            ModRichBodyFormat::BbCode => irori_ui::rich_text::rich_text_bbcode(
                                key,
                                body_text,
                                Some(&self.images),
                                cx,
                            ),
                            ModRichBodyFormat::Markdown | ModRichBodyFormat::Html => {
                                irori_ui::rich_text::rich_text_keyed(key, body_text)
                            }
                        };
                        box_el = box_el.child(div().w_full().min_w_0().child(rich));
                    }
                    box_el.into_any_element()
                }
                ModDetailTab::Versions => {
                    let running = self.is_selected_running(cx);
                    let game_installed = self.selected_game_info().is_some_and(|g| g.is_installed);
                    let any_busy = self.downloading_card_id.is_some();
                    let mut box_el = card_shell();
                    if loaded.nexus_auth_required_for_files && loaded.versions.is_empty() {
                        box_el = box_el.child(
                            h_flex()
                                .w_full()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(t("manage.mod_store.detail.nexus_files_hint")),
                                )
                                .child(
                                    Button::new("mod-detail-connect-nexus")
                                        .outline()
                                        .small()
                                        .rounded_full()
                                        .icon(IconName::Link)
                                        .label(t("manage.mod_store.nexus.connect_short"))
                                        .on_click(cx.listener(|this, _, w, cx| {
                                            this.open_nexus_connect_dialog(w, cx);
                                        })),
                                ),
                        );
                    } else if loaded.versions.is_empty() {
                        box_el = box_el.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(t("manage.mod_store.detail.no_versions")),
                        );
                    } else {
                        let mut rows = v_flex().w_full();
                        for (ix, v) in loaded.versions.iter().enumerate() {
                            let is_installing = detail.installing_version == Some(ix);
                            let entry_clone = v.clone();
                            let can_install = v.download_url.is_some() || v.file_id.is_some();
                            let mut meta_parts = Vec::new();
                            if let Some(d) = &v.published_at {
                                meta_parts.push(d.clone());
                            }
                            if let Some(sz) = v.size_bytes {
                                meta_parts.push(irori_core::util::format_bytes(sz));
                            }
                            let meta_str = meta_parts.join(" · ");
                            rows = rows.child(
                                h_flex()
                                    .w_full()
                                    .flex_wrap()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .py_2p5()
                                    .when(ix > 0, |r| r.border_t_1().border_color(hairline))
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
                                                            .child(SharedString::from(
                                                                v.version.clone(),
                                                            )),
                                                    )
                                                    .when(ix == 0, |r| {
                                                        r.child(ui::tonal_badge(
                                                            t("manage.mod_store.detail.latest"),
                                                            primary,
                                                            None,
                                                            cx,
                                                        ))
                                                    })
                                                    .when_some(v.file_name.clone(), |r, fname| {
                                                        r.child(ui::neutral_badge(
                                                            fname, None, true, cx,
                                                        ))
                                                    })
                                                    .when_some(v.category.clone(), |r, cat| {
                                                        r.child(ui::neutral_badge(
                                                            cat, None, false, cx,
                                                        ))
                                                    }),
                                            )
                                            .when_some(v.notes.clone(), |col, note| {
                                                col.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(muted)
                                                        .line_clamp(2)
                                                        .child(note),
                                                )
                                            })
                                            .when(!meta_str.is_empty(), |col| {
                                                col.child(
                                                    div()
                                                        .text_xs()
                                                        .font_family(mono.clone())
                                                        .text_color(muted)
                                                        .child(meta_str),
                                                )
                                            }),
                                    )
                                    .when(can_install, |row| {
                                        row.child(
                                            Button::new(ElementId::Name(
                                                format!("mod-ver-inst-{ix}").into(),
                                            ))
                                            .outline()
                                            .xsmall()
                                            .rounded_full()
                                            .icon(IconName::Download)
                                            .loading(is_installing)
                                            .disabled(!game_installed || running || any_busy)
                                            .label(t_args(
                                                "manage.mod_store.detail.install_version",
                                                &[("version", v.version.as_str())],
                                            ))
                                            .on_click(cx.listener(move |this, _, w, cx| {
                                                this.install_detail_version(
                                                    ix,
                                                    entry_clone.clone(),
                                                    w,
                                                    cx,
                                                );
                                            })),
                                        )
                                    }),
                            );
                        }
                        box_el = box_el.child(rows);
                    }

                    if let Some(cl) = loaded.changelog.as_deref().filter(|s| !s.trim().is_empty()) {
                        let cl_key = format!("mod-detail-cl:{}", detail.card.id);
                        box_el = box_el.child(
                            v_flex()
                                .w_full()
                                .gap_2()
                                .pt_3()
                                .border_t_1()
                                .border_color(hairline)
                                .child(
                                    div()
                                        .text_xs()
                                        .font_bold()
                                        .text_color(fg)
                                        .child(t("manage.mod_store.detail.changelog")),
                                )
                                .child(irori_ui::rich_text::rich_text_keyed(cl_key, cl)),
                        );
                    }
                    box_el.into_any_element()
                }
                ModDetailTab::Dependencies => card_shell()
                    .child(self.render_dependency_rows(&loaded.dependencies, "tab", cx))
                    .into_any_element(),
                ModDetailTab::Gallery => {
                    let thumbs = loaded.gallery_urls.iter().enumerate().map(|(ix, url)| {
                        let img = art_img(url, 480, false, cx);
                        let active = ix == detail.gallery_idx;
                        div()
                            .id(ElementId::Name(format!("mod-gal-thumb-{ix}").into()))
                            .keyboard_focusable(cx)
                            .w_full()
                            .h(rems(9.5))
                            .rounded(radius)
                            .overflow_hidden()
                            .bg(muted_bg)
                            .border_1()
                            .border_color(if active { primary } else { hairline })
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(d) = &mut this.detail_page {
                                    d.gallery_idx = ix;
                                    d.tab = ModDetailTab::Overview;
                                    cx.notify();
                                }
                            }))
                            .child(match img {
                                Some(el) => el
                                    .size_full()
                                    .object_fit(ObjectFit::Cover)
                                    .into_any_element(),
                                None => div()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(muted)
                                    .child(Icon::new(IconName::Images).small())
                                    .into_any_element(),
                            })
                    });
                    card_shell()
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
        let theme = cx.theme();
        let hairline = hairline_color(cx);

        div()
            .relative()
            .w_full()
            .h(rems(14.5))
            .rounded(theme.radius)
            .overflow_hidden()
            .bg(theme.muted)
            .border_1()
            .border_color(hairline)
            .child(match art {
                Some(img) => img
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                None => div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme.muted_foreground)
                    .child(Icon::new(IconName::Images).large())
                    .into_any_element(),
            })
            .child(
                h_flex()
                    .absolute()
                    .bottom_2()
                    .left_2()
                    .right_2()
                    .items_center()
                    .justify_between()
                    .child(
                        Button::new("mod-gal-prev")
                            .outline()
                            .xsmall()
                            .rounded_full()
                            .icon(IconName::ChevronLeft)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(d) = &mut this.detail_page {
                                    d.gallery_idx = (idx + len - 1) % len;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(ui::neutral_badge(
                        format!("{} / {len}", idx + 1),
                        None,
                        true,
                        cx,
                    ))
                    .child(
                        Button::new("mod-gal-next")
                            .outline()
                            .xsmall()
                            .rounded_full()
                            .icon(IconName::ChevronRight)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(d) = &mut this.detail_page {
                                    d.gallery_idx = (idx + 1) % len;
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .into_any_element()
    }
}
