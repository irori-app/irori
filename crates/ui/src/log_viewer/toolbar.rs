use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonGroup};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, ClipboardItem, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Styled as _, Window, div, rems,
};

use super::{LoadState, LogViewer};
use crate::i18n::{t, t_args};
use crate::models;

impl LogViewer {
    pub(super) fn render_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cur_lang = crate::i18n::language();
        if cur_lang != self.language {
            self.language = cur_lang;
            cx.defer_in(window, |this, window, cx| {
                let placeholder = t("ui.logs.search_placeholder");
                this.query
                    .update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
            });
        }
        v_flex()
            .id("unified-log-viewer")
            .debug_selector(|| "unified-log-viewer".into())
            .size_full()
            .min_h_0()
            .min_w_0()
            .gap_2()
            .children(self.render_banners(cx))
            .child(self.render_toolbar(cx))
            .child(self.render_log_card(window, cx))
            .children(self.render_footer(cx))
            .into_any_element()
    }

    /// Minimal header actions shared by `Settings -> Logs` and the Diagnostics
    /// sheet: 1 primary `Share` button (redacted report) + `⋯` overflow menu.
    pub fn render_header_actions(
        &self,
        id_prefix: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let can_copy = self.can_copy();
        let is_copied = self.copied_report;
        let entity = cx.entity();

        h_flex()
            .gap_1p5()
            .items_center()
            .child(
                Button::new(ElementId::Name(format!("{id_prefix}-share").into()))
                    .small()
                    .outline()
                    .icon(if is_copied {
                        IconName::Check
                    } else {
                        IconName::Copy
                    })
                    .label(if is_copied {
                        t("ui.logs.copied")
                    } else {
                        t("ui.logs.share")
                    })
                    .tooltip(t("ui.logs.copy_report_tooltip"))
                    .disabled(!can_copy)
                    .on_click(cx.listener(|this, _, window, cx| this.copy_bug_report(window, cx))),
            )
            .child(
                Button::new(ElementId::Name(format!("{id_prefix}-more").into()))
                    .small()
                    .outline()
                    .icon(IconName::Ellipsis)
                    .tooltip(t("ui.logs.more_actions"))
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, window, cx| {
                        let (can_copy, can_upload, is_uploading, loaded, uploads, deleting) = {
                            let v = entity.read(cx);
                            (
                                v.can_copy(),
                                v.can_upload(),
                                v.is_uploading(),
                                matches!(v.state, LoadState::Loaded),
                                v.uploads.clone(),
                                v.deleting_uploads.clone(),
                            )
                        };
                        let e_upload = entity.clone();
                        let e_copy = entity.clone();
                        let e_editor = entity.clone();

                        menu = menu
                            .item(
                                PopupMenuItem::new(t("ui.logs.upload"))
                                    .icon(IconName::Upload)
                                    .disabled(!can_upload || is_uploading)
                                    .on_click(move |_, window, cx| {
                                        e_upload
                                            .update(cx, |this, cx| this.confirm_upload(window, cx));
                                    }),
                            )
                            .item(
                                PopupMenuItem::new(t("ui.logs.copy_raw_log"))
                                    .icon(IconName::Copy)
                                    .disabled(!can_copy)
                                    .on_click(move |_, window, cx| {
                                        e_copy.update(cx, |this, cx| this.copy(window, cx));
                                    }),
                            )
                            .separator()
                            .item(
                                PopupMenuItem::new(t("ui.logs.open_in_editor"))
                                    .icon(IconName::ExternalLink)
                                    .disabled(!loaded)
                                    .on_click(move |_, window, cx| {
                                        e_editor
                                            .update(cx, |this, cx| this.open_in_editor(window, cx));
                                    }),
                            )
                            .item(
                                PopupMenuItem::new(t("ui.logs.logs_folder"))
                                    .icon(IconName::FolderOpen)
                                    .on_click(|_, window, cx| {
                                        LogViewer::open_logs_folder(window, cx);
                                    }),
                            );

                        if !uploads.is_empty() {
                            let now = irori_core::util::unix_now();
                            let ent = entity.clone();
                            let sub = PopupMenu::build(window, cx, move |mut sub, _, _| {
                                for u in uploads {
                                    let age_h = now.saturating_sub(u.uploaded_at) / 3600;
                                    let age = if age_h == 0 {
                                        t("ui.logs.upload_age_recent")
                                    } else {
                                        t_args(
                                            "ui.logs.upload_age_hours",
                                            &[("hours", &age_h.to_string())],
                                        )
                                    };
                                    let copy_url = u.url.clone();
                                    let del_token = u.delete_token.clone();
                                    let is_del = deleting.contains(&u.delete_token);
                                    let ent_del = ent.clone();
                                    sub = sub
                                        .item(
                                            PopupMenuItem::new(format!("{} · {age}", u.url))
                                                .icon(IconName::Copy)
                                                .on_click(move |_, _, cx| {
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(copy_url.clone()),
                                                    );
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new(t("ui.logs.delete_upload"))
                                                .icon(IconName::Trash)
                                                .disabled(is_del)
                                                .on_click(move |_, window, cx| {
                                                    ent_del.update(cx, |this, cx| {
                                                        this.forget_upload(
                                                            del_token.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    });
                                                }),
                                        );
                                }
                                sub
                            });
                            menu = menu.separator().item(
                                PopupMenuItem::submenu(t("ui.logs.recent_uploads"), sub)
                                    .icon(IconName::Link),
                            );
                        }
                        menu
                    }),
            )
            .into_any_element()
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let problems = self.verdict.problems();
        let problems_lbl = if problems > 0 {
            format!("{} {problems}", t("ui.logs.filter_problems"))
        } else {
            t("ui.logs.filter_problems").to_string()
        };

        h_flex()
            .w_full()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(
                Input::new(&self.query)
                    .id("log-search")
                    .small()
                    .aria_label(t("ui.logs.search_placeholder"))
                    .prefix(Icon::new(IconName::Search).small())
                    .cleanable(true)
                    .w(rems(15.)),
            )
            .child(
                ButtonGroup::new("log-level")
                    .outline()
                    .small()
                    .child(
                        Button::new("level-all")
                            .label(t("ui.logs.level_all"))
                            .selected(!self.only_problems),
                    )
                    .child(
                        Button::new("level-problems")
                            .label(problems_lbl)
                            .selected(self.only_problems),
                    )
                    .on_click(cx.listener(|this, ix: &Vec<usize>, _, cx| {
                        this.only_problems = matches!(ix.first(), Some(1));
                        this.expanded_row = None;
                        this.refilter(cx);
                    })),
            )
            .when(self.options.show_header_actions, |row| {
                row.child(div().flex_1())
                    .child(self.render_header_actions("lv", cx))
            })
    }

    fn render_banners(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (radius, warning) = {
            let theme = cx.theme();
            (theme.radius, theme.warning)
        };
        let disable_logs = models(cx).settings.read(cx).app.disable_logs;
        let mut out = Vec::new();
        if disable_logs {
            out.push(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_1p5()
                    .gap_2()
                    .items_center()
                    .rounded(radius)
                    .border_1()
                    .border_color(warning.opacity(0.4))
                    .bg(warning.opacity(0.1))
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .small()
                            .text_color(warning),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .truncate()
                            .child(t("ui.logs.disabled_banner")),
                    )
                    .child(
                        Button::new("lv-reenable")
                            .xsmall()
                            .outline()
                            .label(t("ui.logs.reenable_action"))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.toggle_write_logs(true, cx)),
                            ),
                    )
                    .into_any_element(),
            );
        }
        if let Some(top) = self.render_top_section(cx) {
            out.push(top);
        }
        out
    }
}
