//! Press source filters and inline settings panel for `Stores -> News -> Gaming news`: toggles the 5
//! built-in gaming-only RSS presets and adds or removes custom RSS/Atom feeds.

use super::gaming_cards::source_dot_color;
use super::widgets::{dropdown_btn, menu_item};
use crate::common::tonal_pill_surface;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use irori_ui::style::KeyboardFocusable as _;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    px, rems,
};
use irori_services_discover::{CustomFeed, PRESET_FEEDS, validate_feed_url};
use irori_ui::components::{CapsuleBtnVariant, status_dot};
use irori_ui::i18n::t;
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;
use irori_ui::toast::Toast;

use super::widgets::{eid, pill_btn};
use super::{NewsSection, now_unix};
use crate::common::{
    cap_btn_xs, capsule_input, divided_list, heading_xs, muted_xs, notify_success, row_between,
};

fn source_row(
    source_id: &str,
    leading: Option<AnyElement>,
    name: SharedString,
    url: &str,
    trailing: AnyElement,
    cx: &App,
) -> AnyElement {
    let display_url = irori_ui::web_url_display(url).unwrap_or_else(|| url.to_string());
    let tip = super::widgets::join_meta(&[name.as_ref(), &display_url]);
    let text = v_flex()
        .id(eid(format!("source-info-{source_id}")))
        .tooltip(move |window, cx| crate::common::plain_tooltip(tip.clone(), window, cx))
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

fn preset_rows(
    news: &NewsSection,
    view: &gpui_kit::Entity<NewsSection>,
    cx: &App,
) -> Vec<AnyElement> {
    let cfg = &news.gaming.config;
    let saving = news.saving_sources;
    let c = UiColors::of(cx);
    PRESET_FEEDS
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
                .disabled(saving)
                .accessibility_label(preset.name)
                .tooltip(super::widgets::join_meta(&[preset.name, preset.url]))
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
            source_row(
                preset.id,
                Some(halo),
                preset.name.into(),
                preset.url,
                toggle,
                cx,
            )
        })
        .collect()
}

pub(super) struct SourceFields {
    name: gpui_kit::Entity<InputState>,
    url: gpui_kit::Entity<InputState>,
}

impl NewsSection {
    pub(super) fn close_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.source_fields = None;
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub(super) fn open_sources_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.source_fields.is_some() {
            self.close_sources(window, cx);
            return;
        }
        let name_input = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("manage.news.gaming.custom_name")));
        let url_input = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("manage.news.gaming.custom_url")));
        self.source_fields = Some(SourceFields {
            name: name_input,
            url: url_input,
        });
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub(super) fn sources_panel(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let fields = self.source_fields.as_ref()?;
        let (name_input, url_input) = (&fields.name, &fields.url);
        let view = cx.entity();
        let cfg = &self.gaming.config;
        let saving = self.saving_sources;
        let c = UiColors::of(cx);
        let preset_rows = preset_rows(self, &view, cx);
        let custom_list = (!cfg.custom_feeds.is_empty()).then(|| {
            let rows: Vec<AnyElement> = cfg
                .custom_feeds
                .iter()
                .map(|custom| {
                    let (removed, v) = (custom.clone(), view.clone());
                    let mut rm_btn = cap_btn_xs(
                        eid(format!("custom-rm-{}", custom.id)),
                        CapsuleBtnVariant::Ghost,
                        Some(IconName::Trash),
                        t("manage.news.gaming.remove_feed"),
                        move |_, window, cx| {
                            let feed = removed.clone();
                            v.update(cx, |this, cx| this.remove_source(feed, window, cx));
                        },
                    );
                    rm_btn.disabled = saving;
                    let tip = super::widgets::join_meta(&[
                        t("manage.news.gaming.remove_feed").as_ref(),
                        &custom.name,
                    ]);
                    rm_btn.a11y_label = Some(tip.clone());
                    rm_btn.tooltip = Some(tip);
                    source_row(
                        &custom.id,
                        None,
                        custom.name.clone().into(),
                        &custom.url,
                        rm_btn.into_any_element(),
                        cx,
                    )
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
        let (view_add, add_name, add_url) = (view.clone(), name_input.clone(), url_input.clone());
        let add_btn = pill_btn(
            "gaming-add-custom",
            IconName::Plus,
            t("manage.news.gaming.add_feed"),
            true,
        )
        .disabled(saving)
        .debug_selector(|| "gaming-add-custom".into())
        .on_click(move |_, window, cx| {
            let raw_url = add_url.read(cx).value().to_string();
            let Ok(url) = validate_feed_url(&raw_url) else {
                Toast::error(t("manage.news.gaming.invalid_url")).push(window, cx);
                return;
            };
            if view_add
                .read(cx)
                .gaming
                .config
                .custom_feeds
                .iter()
                .any(|feed| feed.url == url)
                || PRESET_FEEDS.iter().any(|preset| preset.url == url)
            {
                Toast::error(t("manage.news.gaming.duplicate_feed")).push(window, cx);
                return;
            }
            let raw_name = add_name.read(cx).value().trim().to_string();
            let name = if raw_name.is_empty() {
                url.clone()
            } else {
                raw_name
            };
            let known = &view_add.read(cx).gaming.config.custom_feeds;
            let mut suffix = now_unix();
            while known.iter().any(|f| f.id == format!("custom-{suffix}")) {
                suffix += 1;
            }
            let id = format!("custom-{suffix}");
            let (name_field, url_field) = (add_name.clone(), add_url.clone());
            let original_name = add_name.read(cx).value();
            view_add.update(cx, |this, cx| {
                this.save_sources(
                    window,
                    cx,
                    |cfg| {
                        cfg.custom_feeds.push(CustomFeed { id, name, url });
                    },
                    move |window, cx| {
                        if name_field.read(cx).value() == original_name
                            && url_field.read(cx).value().as_ref() == raw_url.as_str()
                        {
                            name_field.update(cx, |i, cx| i.set_value("", window, cx));
                            url_field.update(cx, |i, cx| i.set_value("", window, cx));
                        }
                        notify_success(t("manage.news.gaming.feed_saved"), window, cx);
                    },
                );
            });
        });

        let presets_head = heading_xs(t("manage.news.gaming.presets_heading"), cx);
        let contents = v_flex()
            .id("gaming-sources-scroll")
            .overflow_y_scrollbar()
            .min_h_0()
            .flex_1()
            .w_full()
            .pr_2()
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
                    .child(field(name_input, IconName::Tag))
                    .child(field(url_input, IconName::Link))
                    .child(h_flex().w_full().justify_end().pt_0p5().child(add_btn)),
            )
            .into_any_element();

        let close = super::widgets::icon_btn(
            "gaming-sources-close",
            IconName::X,
            t("manage.news.gaming.close"),
        )
        .debug_selector(|| "gaming-sources-close".into())
        .on_click(cx.listener(|this, _, window, cx| this.close_sources(window, cx)));
        let w = irori_ui::style::visible_size(window).width / window.rem_size();
        Some(
            v_flex()
                .debug_selector(|| "gaming-sources-panel".into())
                .w(rems((w * 0.24).clamp(22., 30.)))
                .max_w_full()
                .h_full()
                .min_h_0()
                .flex_shrink_0()
                .border_l_1()
                .border_color(c.hairline)
                .bg(c.secondary.opacity(0.24))
                .p_3()
                .gap_3()
                .child(
                    row_between()
                        .gap_2()
                        .child(
                            div()
                                .text_lg()
                                .font_semibold()
                                .child(t("manage.news.gaming.sources_title")),
                        )
                        .child(close),
                )
                .child(muted_xs(t("manage.news.gaming.sources_tip"), cx))
                .children(self.reset_recommendations(cx))
                .child(contents)
                .into_any_element(),
        )
    }

    fn reset_recommendations(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let prefs = &self.gaming.prefs;
        if prefs.hidden.is_empty()
            && prefs.interests.is_empty()
            && prefs.muted_games.is_empty()
            && prefs.muted_sources.is_empty()
        {
            return None;
        }
        Some(
            pill_btn(
                "press-reset",
                IconName::RefreshCw,
                t("manage.news.personal.reset"),
                false,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let p = std::sync::Arc::make_mut(&mut this.gaming.prefs);
                p.muted_games.clear();
                p.muted_sources.clear();
                p.hidden.clear();
                p.interests.clear();
                this.preferences_changed(cx);
            }))
            .into_any_element(),
        )
    }
    fn remove_source(&mut self, feed: CustomFeed, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let index = self
            .gaming
            .config
            .custom_feeds
            .iter()
            .position(|f| f.id == feed.id)
            .unwrap_or_default();
        let id = feed.id.clone();
        self.save_sources(
            window,
            cx,
            |cfg| cfg.custom_feeds.retain(|f| f.id != id),
            move |window, cx| {
                Toast::info(t("manage.news.gaming.feed_removed"))
                    .action(move |_, _, cx| {
                        let (undo, target, note) =
                            (feed.clone(), weak.clone(), cx.entity().downgrade());
                        Button::new("undo-feed-removal")
                            .small()
                            .outline()
                            .label(t("manage.news.undo"))
                            .on_click(move |_, window, cx| {
                                if let Some(target) = target.upgrade() {
                                    target.update(cx, |this, cx| {
                                        if this.saving_sources {
                                            return;
                                        }
                                        if !this
                                            .gaming
                                            .config
                                            .custom_feeds
                                            .iter()
                                            .any(|f| f.url == undo.url)
                                        {
                                            this.update_gaming_config(window, cx, |cfg| {
                                                let mut restored = undo.clone();
                                                while cfg
                                                    .custom_feeds
                                                    .iter()
                                                    .any(|f| f.id == restored.id)
                                                {
                                                    restored.id.push('_');
                                                }
                                                cfg.custom_feeds.insert(
                                                    index.min(cfg.custom_feeds.len()),
                                                    restored,
                                                );
                                            });
                                        }
                                        if let Some(note) = note.upgrade() {
                                            note.update(cx, |n, cx| n.dismiss(window, cx));
                                        }
                                    });
                                }
                            })
                    })
                    .push(window, cx);
            },
        );
    }
}

impl NewsSection {
    pub(super) fn render_gaming_toolbar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let primary = UiColors::of(cx).primary;
        let disabled = &self.gaming.config.disabled_presets;
        let mut sources: Vec<_> = std::iter::once((None, t("manage.news.gaming.all_sources")))
            .chain(
                PRESET_FEEDS
                    .iter()
                    .filter(|p| !disabled.iter().any(|d| d == p.id))
                    .map(|p| (Some(p.id.to_string()), p.name.into())),
            )
            .chain(
                self.gaming
                    .config
                    .custom_feeds
                    .iter()
                    .map(|c| (Some(c.id.clone()), c.name.clone().into())),
            )
            .collect();

        let matched = self.gaming.library_matches.len();
        let library = (matched > 0 || self.gaming.library_only).then(|| {
            tonal_pill_surface("gaming-library-only", self.gaming.library_only, primary, cx)
                .keyboard_focusable(cx)
                .debug_selector(|| "gaming-library-only".into())
                .tooltip(|window, cx| {
                    crate::common::plain_tooltip(
                        t("manage.news.gaming.library_filter_tip"),
                        window,
                        cx,
                    )
                })
                .flex_shrink_0()
                .child(Icon::new(IconName::Gamepad2).xsmall())
                .child(t("manage.news.gaming.library_filter"))
                .when(matched > 0, |el| el.child(matched.to_string()))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.gaming.library_only = !this.gaming.library_only;
                    this.gaming.reset_pagination();
                    cx.notify();
                }))
        });
        let width = irori_ui::style::visible_size(window).width / window.rem_size();
        let slots =
            (((width - if self.embedded { 44. } else { 14. }) / 8.5).floor() as usize).max(1);
        let extra = sources.split_off(sources.len().min(slots));
        let more = (!extra.is_empty()).then(|| {
            let view = cx.entity().downgrade();
            let selected = self.gaming.selected_source.clone();
            let label = extra
                .iter()
                .find(|(id, _)| *id == selected)
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| t("manage.news.gaming.more_sources"));
            dropdown_btn("gaming-more-sources", IconName::Ellipsis, label)
                .max_w(rems(11.))
                .debug_selector(|| "gaming-more-sources".into())
                .dropdown_menu(move |mut menu, _, _| {
                    for (id, name) in &extra {
                        let target = id.clone();
                        menu = menu.item(menu_item(
                            name.clone(),
                            None,
                            Some(*id == selected),
                            &view,
                            move |this, _, cx| {
                                this.gaming.selected_source = target.clone();
                                this.gaming.reset_pagination();
                                cx.notify();
                            },
                        ));
                    }
                    menu
                })
        });
        let mut source_buttons = sources
            .into_iter()
            .enumerate()
            .map(|(ix, (target, label))| {
                let active = self.gaming.selected_source.as_deref() == target.as_deref()
                    && (target.is_some() || !self.gaming.library_only);
                let dot_color = target.as_deref().map(source_dot_color);
                tonal_pill_surface(eid(format!("gaming-source-pill-{ix}")), active, primary, cx)
                    .keyboard_focusable(cx)
                    .flex_shrink_0()
                    .when_some(dot_color, |pill, color| {
                        pill.child(status_dot(px(7.), color))
                    })
                    .debug_selector(move || format!("gaming-source-pill-{ix}"))
                    .tooltip({
                        let full_label = label.clone();
                        move |window, cx| {
                            crate::common::plain_tooltip(full_label.clone(), window, cx)
                        }
                    })
                    .child(div().max_w(rems(14.)).truncate().child(label))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.gaming.selected_source != target
                            || (target.is_none() && this.gaming.library_only)
                        {
                            if target.is_none() {
                                this.gaming.library_only = false;
                            }
                            this.gaming.selected_source = target.clone();
                            this.gaming.reset_pagination();
                            cx.notify();
                        }
                    }))
            });
        let pills = h_flex()
            .id("gaming-source-strip")
            .flex_1()
            .min_w_0()
            .h_auto()
            .overflow_x_scrollbar()
            .items_center()
            .gap_1p5()
            .children(source_buttons.next())
            .children(library)
            .children(source_buttons)
            .children(more);

        row_between()
            .debug_selector(|| "news-gaming-toolbar".into())
            .gap_2()
            .child(pills)
            .when(self.embedded, |row| {
                row.child(self.render_trailing_controls(window, cx))
            })
            .into_any_element()
    }
}
