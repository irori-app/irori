//! News sources dialog for `Stores -> News -> Gaming news`: toggles the 5
//! built-in gaming-only RSS presets and adds or removes custom RSS/Atom feeds.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, Window, div, rems,
};
use irori_services_discover::{CustomFeed, PRESET_FEEDS, validate_feed_url};
use irori_ui::components::{
    CapsuleBtnVariant, ModalBodyFn, ModalFooterFn, ModalShellSpec, close_modal_button,
    modal_footer, open_modal_shell,
};
use irori_ui::i18n::t;
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;
use irori_ui::toast::Toast;

use super::widgets::{eid, pill_btn};
use super::{NewsSection, now_unix};
use crate::common::{
    cap_btn_xs, capsule_input, divided_list, heading_xs, info_tip, muted_xs, notify_success,
    row_between,
};

fn source_row(
    leading: Option<AnyElement>,
    name: SharedString,
    url: &str,
    trailing: AnyElement,
    cx: &App,
) -> AnyElement {
    let display_url = irori_ui::web_url_display(url).unwrap_or_else(|| url.to_string());
    let text = v_flex()
        .flex_1()
        .min_w_0()
        .gap_0p5()
        .child(div().text_sm().font_medium().truncate().child(name))
        .child(muted_xs(display_url, cx).truncate());
    row_between()
        .gap_3()
        .px_3()
        .py_2()
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2p5()
                .children(leading)
                .child(text),
        )
        .child(trailing)
        .into_any_element()
}

impl NewsSection {
    pub(super) fn open_sources_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name_input = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("manage.news.gaming.custom_name")));
        let url_input = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("manage.news.gaming.custom_url")));
        let view = cx.entity();

        let spec = ModalShellSpec {
            scroll: Some(("news-sources-dialog-scroll".into(), 34.0)),
            ..ModalShellSpec::new(t("manage.news.gaming.sources_title"), 32.0)
        };
        let body: ModalBodyFn = Rc::new(move |window, cx| {
            let cfg = view.read(cx).gaming.config.clone();
            let c = UiColors::of(cx);

            let preset_rows: Vec<AnyElement> = PRESET_FEEDS
                .iter()
                .map(|preset| {
                    let enabled = !cfg.disabled_presets.iter().any(|d| d == preset.id);
                    let (pid, v) = (preset.id.to_string(), view.clone());
                    let halo = icon_halo(
                        IconName::Radio,
                        if enabled { c.info } else { c.muted },
                        rems(1.55),
                        cx,
                    )
                    .into_any_element();
                    let toggle = Switch::new(eid(format!("preset-sw-{}", preset.id)))
                        .checked(enabled)
                        .on_click(move |checked, window, cx| {
                            let (pid, on) = (pid.clone(), *checked);
                            v.update(cx, |this, cx| {
                                this.update_gaming_config(window, cx, |cfg| {
                                    cfg.disabled_presets.retain(|d| d != &pid);
                                    if !on {
                                        cfg.disabled_presets.push(pid);
                                    }
                                });
                            });
                        })
                        .into_any_element();
                    source_row(Some(halo), preset.name.into(), preset.url, toggle, cx)
                })
                .collect();

            let custom_list = (!cfg.custom_feeds.is_empty()).then(|| {
                let rows: Vec<AnyElement> = cfg
                    .custom_feeds
                    .iter()
                    .map(|custom| {
                        let (rid, v) = (custom.id.clone(), view.clone());
                        let rm_btn = cap_btn_xs(
                            eid(format!("custom-rm-{}", custom.id)),
                            CapsuleBtnVariant::Ghost,
                            Some(IconName::Trash),
                            t("manage.news.gaming.remove_feed"),
                            move |_, window, cx| {
                                let rid = rid.clone();
                                v.update(cx, |this, cx| {
                                    this.update_gaming_config(window, cx, |cfg| {
                                        cfg.custom_feeds.retain(|f| f.id != rid);
                                    });
                                });
                            },
                        )
                        .into_any_element();
                        source_row(None, custom.name.clone().into(), &custom.url, rm_btn, cx)
                    })
                    .collect();
                divided_list(rows, cx)
            });

            let field = |input, icon| {
                let ic = Icon::new(icon)
                    .small()
                    .text_color(c.muted)
                    .into_any_element();
                capsule_input(input, Some(ic), true, true, window, cx)
            };
            let (view_add, add_name, add_url) =
                (view.clone(), name_input.clone(), url_input.clone());
            let add_btn = pill_btn(
                "gaming-add-custom",
                IconName::Plus,
                t("manage.news.gaming.add_feed"),
                false,
            )
            .on_click(move |_, window, cx| {
                let raw_url = add_url.read(cx).value().to_string();
                let Ok(url) = validate_feed_url(&raw_url) else {
                    Toast::error(t("manage.news.gaming.invalid_url")).push(window, cx);
                    return;
                };
                let raw_name = add_name.read(cx).value().trim().to_string();
                let name = if raw_name.is_empty() {
                    url.clone()
                } else {
                    raw_name
                };
                let id = format!("custom-{}", now_unix());
                view_add.update(cx, |this, cx| {
                    this.update_gaming_config(window, cx, |cfg| {
                        if !cfg.custom_feeds.iter().any(|f| f.url == url) {
                            cfg.custom_feeds.push(CustomFeed { id, name, url });
                        }
                    });
                });
                add_name.update(cx, |i, cx| i.set_value("", window, cx));
                add_url.update(cx, |i, cx| i.set_value("", window, cx));
                notify_success(t("manage.news.gaming.feed_saved"), window, cx);
            });

            let presets_head = h_flex()
                .items_center()
                .gap_1()
                .child(heading_xs(t("manage.news.gaming.presets_heading"), cx))
                .child(info_tip(
                    "news-sources-info",
                    t("manage.news.gaming.sources_tip"),
                    cx,
                ));

            v_flex()
                .w_full()
                .pr_1()
                .gap_4()
                .child(
                    v_flex()
                        .w_full()
                        .gap_2()
                        .child(presets_head)
                        .child(divided_list(preset_rows, cx)),
                )
                .child(
                    v_flex()
                        .w_full()
                        .gap_2()
                        .child(heading_xs(t("manage.news.gaming.custom_heading"), cx))
                        .children(custom_list)
                        .child(field(&name_input, IconName::Tag))
                        .child(field(&url_input, IconName::Link))
                        .child(h_flex().w_full().justify_end().pt_0p5().child(add_btn)),
                )
                .into_any_element()
        });
        let footer: ModalFooterFn = Rc::new(|_, cx| {
            let close = close_modal_button("gaming-sources-done", t("manage.news.gaming.close"));
            modal_footer(None, vec![close], cx)
        });
        open_modal_shell(spec, body, Some(footer), window, cx);
    }
}
