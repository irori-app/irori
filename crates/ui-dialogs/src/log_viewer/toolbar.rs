use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, ClipboardItem, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};

use super::{LoadState, LogViewer};
use crate::game_log::LevelFilter;
use irori_ui::components::{CapsuleTab, CapsuleTabs};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_strong, hover_wash};

impl LogViewer {
    pub(super) fn render_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cur_lang = irori_ui::i18n::language();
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
        let share = cx.entity();
        let is_copied = self.copied_report;
        let entity = cx.entity();

        h_flex()
            .gap_1p5()
            .items_center()
            .child(
                Button::new(ElementId::Name(format!("{id_prefix}-share").into()))
                    .small()
                    .outline()
                    .rounded(px(999.))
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
                    .disabled(!self.can_copy() && !self.can_upload())
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                        let v = share.read(cx);
                        let review = share.clone();
                        let copy = share.clone();
                        let upload = share.clone();
                        menu.item(
                            PopupMenuItem::new(t("ui.logs.review"))
                                .icon(IconName::FileText)
                                .disabled(!v.can_copy())
                                .on_click(move |_, w, cx| {
                                    review.update(cx, |v, cx| v.review_report(w, cx))
                                }),
                        )
                        .item(
                            PopupMenuItem::new(t("ui.logs.copy_raw_log"))
                                .icon(IconName::Copy)
                                .disabled(!v.can_copy())
                                .on_click(move |_, w, cx| copy.update(cx, |v, cx| v.copy(w, cx))),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::new(t("ui.logs.upload"))
                                .icon(IconName::Upload)
                                .disabled(!v.can_upload())
                                .on_click(move |_, w, cx| {
                                    upload.update(cx, |v, cx| v.confirm_upload(w, cx))
                                }),
                        )
                    }),
            )
            .child(
                Button::new(ElementId::Name(format!("{id_prefix}-more").into()))
                    .small()
                    .outline()
                    .rounded(px(999.))
                    .icon(IconName::Ellipsis)
                    .accessibility_label(t("ui.logs.more_actions"))
                    .tooltip(t("ui.logs.more_actions"))
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, window, cx| {
                        let (loaded, uploads, deleting) = {
                            let v = entity.read(cx);
                            (
                                matches!(v.state, LoadState::Loaded),
                                v.uploads.clone(),
                                v.deleting_uploads.clone(),
                            )
                        };
                        let e_editor = entity.clone();
                        menu = menu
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
                            let sub = PopupMenu::build(window, cx, move |mut sub, _, cx| {
                                let danger = cx.theme().danger;
                                for (idx, u) in uploads.into_iter().enumerate() {
                                    if idx > 0 {
                                        sub = sub.separator();
                                    }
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
                                                .on_click(move |_, window, cx| {
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(copy_url.clone()),
                                                    );
                                                    window.push_notification(
                                                        Notification::success(t(
                                                            "ui.logs.link_copied",
                                                        )),
                                                        cx,
                                                    );
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new(t("ui.logs.delete_upload"))
                                                .icon(Icon::new(IconName::Trash).text_color(danger))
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
        let v = self.verdict;
        let err_badge = (v.errors > 0).then(|| v.errors.to_string().into());
        let warn_badge = (v.warnings > 0).then(|| v.warnings.to_string().into());
        let selected_ix = match self.filter {
            LevelFilter::All => 0,
            LevelFilter::Errors => 1,
            LevelFilter::Warnings => 2,
        };
        let search_shell = div()
            .w(rems(15.))
            .max_w_full()
            .px_2()
            .rounded_full()
            .bg(cx.theme().background)
            .border_1()
            .border_color(hairline_strong(cx))
            .child(
                Input::new(&self.query)
                    .id("log-search")
                    .appearance(false)
                    .small()
                    .aria_label(t("ui.logs.search_placeholder"))
                    .prefix(Icon::new(IconName::Search).small())
                    .cleanable(true)
                    .w_full(),
            );

        let show_noise_chip = v.harmless > 0 && self.filter != LevelFilter::Errors;
        let noise_chip = show_noise_chip.then(|| {
            let theme = cx.theme();
            let primary = theme.primary;
            let active_fg = legible(
                primary,
                &[theme.background, theme.secondary],
                TEXT_CONTRAST,
                cx,
            );
            let border = hairline_strong(cx);
            let hover = hover_wash(cx);
            let fg = theme.foreground;
            let muted_fg = theme.muted_foreground;
            let active = self.hide_noise;
            h_flex()
                .id("lv-hide-noise")
                .keyboard_focusable(cx)
                .cursor_pointer()
                .items_center()
                .gap_1()
                .px_2p5()
                .py_1()
                .rounded_full()
                .border_1()
                .text_xs()
                .when(active, |el| {
                    el.bg(primary.opacity(0.16))
                        .border_color(primary)
                        .text_color(active_fg)
                })
                .when(!active, |el| {
                    el.border_color(border)
                        .text_color(muted_fg)
                        .hover(move |s| s.bg(hover).text_color(fg))
                })
                .child(t("ui.logs.hide_noise"))
                .child(div().opacity(0.75).child(v.harmless.to_string()))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hide_noise = !this.hide_noise;
                    this.expanded_row = None;
                    this.refilter(cx);
                }))
        });

        let show_fallback_actions =
            self.options.show_header_actions && !matches!(self.state, LoadState::Loaded);

        h_flex()
            .w_full()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(search_shell)
            .child(
                CapsuleTabs::new("log-level")
                    .selected_index(selected_ix)
                    .child(CapsuleTab::new(t("ui.logs.level_all")))
                    .child(CapsuleTab::new(t("ui.logs.level_errors")).opt_badge(err_badge))
                    .child(CapsuleTab::new(t("ui.logs.level_warnings")).opt_badge(warn_badge))
                    .on_click(cx.listener(|this, ix: &usize, _, cx| {
                        this.filter = match *ix {
                            1 => LevelFilter::Errors,
                            2 => LevelFilter::Warnings,
                            _ => LevelFilter::All,
                        };
                        this.filter_user_picked = true;
                        this.expanded_row = None;
                        this.refilter(cx);
                    })),
            )
            .children(noise_chip)
            .when(show_fallback_actions, |row| {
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
                            .rounded(px(999.))
                            .label(t("ui.logs.reenable_action"))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.toggle_write_logs(true, cx)),
                            ),
                    )
                    .into_any_element(),
            );
        }
        out.extend(self.render_top_sections(cx));
        out
    }
}
