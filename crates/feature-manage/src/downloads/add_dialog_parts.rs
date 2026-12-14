//! Sub-sections of the `+ Add download` modal: opt-in BitTorrent consent and
//! copyable `aria2c` readiness card, torrent/magnet file picker, and direct
//! `After download` option switches.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::util::format_bytes;
use irori_services::Aria2Status;
use irori_ui::i18n::{t, t_args};

use super::add_dialog::{AddDownloadDialog, PreviewState};
use crate::common::PILL;

impl AddDownloadDialog {
    pub(super) fn render_bt_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.is_bt_source() || self.using_debrid() {
            return None;
        }
        let theme = cx.theme();
        let radius_lg = theme.radius_lg;
        let radius = theme.radius;
        let bg = theme.background;
        let border = irori_ui::surface::hairline_color(cx);
        let muted = theme.muted_foreground;
        let group_box = theme.secondary;
        let fg = theme.foreground;

        if !self.bittorrent_enabled(cx) {
            if self.active_debrid.is_none() {
                return Some(self.render_bt_choice_tiles(cx));
            }
            return Some(
                v_flex()
                    .p_3()
                    .gap_2p5()
                    .rounded(radius_lg)
                    .bg(group_box)
                    .border_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .w_full()
                            .gap_3()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .child(t("manage.downloads.add.bt.enable_title")),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .child(t("manage.downloads.add.bt.consent")),
                                    ),
                            )
                            .when_some(self.active_debrid, |row, provider| {
                                row.child(self.render_route_switcher(provider, cx))
                            }),
                    )
                    .child(
                        h_flex().justify_end().child(
                            Button::new("add-bt-enable")
                                .primary()
                                .small()
                                .rounded(PILL)
                                .label(t("manage.downloads.add.bt.enable"))
                                .on_click(cx.listener(|this, _, _, cx| this.enable_bittorrent(cx))),
                        ),
                    )
                    .into_any_element(),
            );
        }
        if self.checking_aria2 {
            return Some(
                h_flex()
                    .p_3()
                    .gap_2p5()
                    .items_center()
                    .rounded(radius_lg)
                    .bg(group_box)
                    .border_1()
                    .border_color(border)
                    .child(Spinner::new().small())
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("manage.downloads.add.bt.checking")),
                    )
                    .into_any_element(),
            );
        }
        if let Some(Aria2Status::Ready {
            update_available: true,
            ..
        }) = &self.aria2_status
        {
            return Some(
                h_flex()
                    .p_3()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .rounded(radius_lg)
                    .bg(group_box)
                    .border_1()
                    .border_color(border)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .child(t("manage.downloads.add.bt.aria2_update_title")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(t("manage.downloads.add.bt.aria2_update_body")),
                            ),
                    )
                    .child(
                        Button::new("add-aria2-update")
                            .outline()
                            .small()
                            .rounded(PILL)
                            .label(t("manage.downloads.add.bt.update_aria2"))
                            .loading(self.installing_aria2)
                            .disabled(self.installing_aria2)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.install_aria2(window, cx)),
                            ),
                    )
                    .into_any_element(),
            );
        }
        let Some(Aria2Status::Missing {
            can_auto_install,
            install_command,
            install_hint,
            can_open_terminal,
        }) = &self.aria2_status
        else {
            return None;
        };
        let can_auto = *can_auto_install;
        let can_terminal = *can_open_terminal;
        let command = install_command.clone();
        let hint = install_hint.clone();
        let warning = theme.warning;
        let primary = theme.primary;
        let mono = theme.mono_font_family.clone();
        let copied = self.aria2_copied;

        let generic_hint =
            irori_services::web_downloads::aria2_download::GENERIC_LINUX_INSTALL_HINT;
        let body: SharedString = if can_auto {
            t("manage.downloads.add.bt.aria2_auto_body")
        } else if hint.trim().is_empty() || hint.trim() == generic_hint {
            t("manage.downloads.add.bt.aria2_manual_body")
        } else {
            hint.into()
        };

        Some(
            v_flex()
                .id("add-aria2-missing-card")
                .debug_selector(|| "add-aria2-missing-card".into())
                .p_4()
                .gap_3()
                .rounded(radius_lg)
                .bg(group_box)
                .border_1()
                .border_color(warning.opacity(0.45))
                .child(
                    h_flex()
                        .items_start()
                        .justify_between()
                        .flex_wrap()
                        .gap_2p5()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_start()
                                .gap_2p5()
                                .child(div().pt_0p5().flex_shrink_0().child(
                                    Icon::new(IconName::CircleAlert).small().text_color(warning),
                                ))
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_0p5()
                                        .child(div().text_xs().font_semibold().child(t(
                                            "manage.downloads.add.bt.aria2_missing_title",
                                        )))
                                        .child(div().text_xs().text_color(muted).child(body)),
                                ),
                        )
                        .when_some(self.active_debrid, |row, provider| {
                            row.child(self.render_route_switcher(provider, cx))
                        }),
                )
                .when(!can_auto, |box_el| {
                    box_el.when_some(command.clone(), |box_el, cmd| {
                        let box_cmd = cmd.clone();
                        let btn_cmd = cmd.clone();
                        box_el.child(
                            h_flex()
                                .id("add-aria2-cmd-box")
                                .debug_selector(|| "add-aria2-cmd-box".into())
                                .cursor_pointer()
                                .px_3p5()
                                .py_2()
                                .gap_3()
                                .items_center()
                                .justify_between()
                                .rounded(radius)
                                .bg(bg)
                                .border_1()
                                .border_color(border)
                                .hover(move |s| s.border_color(primary))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.copy_aria2_command(&box_cmd, window, cx);
                                }))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .font_family(mono.clone())
                                        .text_color(fg)
                                        .child(cmd),
                                )
                                .child(
                                    Button::new("add-aria2-copy")
                                        .debug_selector(|| "add-aria2-copy".into())
                                        .outline()
                                        .xsmall()
                                        .rounded(PILL)
                                        .icon(if copied {
                                            IconName::Check
                                        } else {
                                            IconName::Copy
                                        })
                                        .label(if copied {
                                            t("manage.updates.irori_copied")
                                        } else {
                                            t("manage.downloads.add.bt.copy")
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.copy_aria2_command(&btn_cmd, window, cx);
                                        })),
                                ),
                        )
                    })
                })
                .child(
                    h_flex()
                        .items_center()
                        .flex_wrap()
                        .gap_2()
                        .when(can_auto, |row| {
                            row.child(
                                Button::new("add-aria2-install")
                                    .primary()
                                    .small()
                                    .rounded(PILL)
                                    .label(t("manage.downloads.add.bt.install_aria2"))
                                    .loading(self.installing_aria2)
                                    .disabled(self.installing_aria2)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.install_aria2(window, cx)
                                    })),
                            )
                        })
                        .when(!can_auto, |row| {
                            row.when_some(can_terminal.then_some(command).flatten(), |row, cmd| {
                                row.child(
                                    Button::new("add-aria2-open-terminal")
                                        .debug_selector(|| "add-aria2-open-terminal".into())
                                        .outline()
                                        .small()
                                        .rounded(PILL)
                                        .icon(IconName::Terminal)
                                        .label(t("manage.downloads.add.bt.open_terminal"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_aria2_in_terminal(cmd.clone(), window, cx);
                                        })),
                                )
                            })
                            .child(
                                Button::new("add-aria2-recheck")
                                    .outline()
                                    .small()
                                    .rounded(PILL)
                                    .label(t("manage.downloads.add.bt.check_again"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.check_aria2_status(window, cx)
                                    })),
                            )
                            .when_some(
                                self.active_debrid,
                                |row, provider| {
                                    row.child(
                                        Button::new("add-aria2-use-debrid")
                                            .ghost()
                                            .small()
                                            .rounded(PILL)
                                            .icon(IconName::CloudDownload)
                                            .label(t_args(
                                                "manage.downloads.add.debrid.use_provider",
                                                &[("provider", provider.display_name())],
                                            ))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.set_transport(
                                                    irori_services::WebDownloadTransport::Debrid(
                                                        provider,
                                                    ),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                },
                            )
                        }),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_preview(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme();
        let radius_lg = theme.radius_lg;
        let surface = theme.secondary;
        let border = irori_ui::surface::hairline_color(cx);
        let muted = theme.muted_foreground;
        let danger = theme.danger;

        match &self.preview {
            PreviewState::Idle => None,
            PreviewState::Loading { is_magnet, .. } => {
                Some(
                    h_flex()
                        .p_3()
                        .gap_3()
                        .items_center()
                        .justify_between()
                        .rounded(radius_lg)
                        .bg(surface)
                        .border_1()
                        .border_color(border)
                        .child(
                            h_flex()
                                .gap_2p5()
                                .items_center()
                                .min_w_0()
                                .child(Spinner::new().small())
                                .child(div().text_xs().font_medium().truncate().child(
                                    if *is_magnet {
                                        t("manage.downloads.add.magnet.reading")
                                    } else {
                                        t("manage.downloads.add.torrent.reading")
                                    },
                                )),
                        )
                        .child(
                            Button::new("add-preview-cancel")
                                .outline()
                                .xsmall()
                                .rounded(PILL)
                                .label(t("manage.downloads.cancel"))
                                .on_click(cx.listener(|this, _, _, cx| this.cancel_preview(cx))),
                        )
                        .into_any_element(),
                )
            }
            PreviewState::Error { message, .. } => Some(
                h_flex()
                    .p_3()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .rounded(radius_lg)
                    .bg(surface)
                    .border_1()
                    .border_color(danger.opacity(0.4))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(danger)
                            .line_clamp(2)
                            .child(message.clone()),
                    )
                    .child(
                        Button::new("add-preview-retry")
                            .outline()
                            .xsmall()
                            .rounded(PILL)
                            .label(t("manage.downloads.history.retry"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.preview = PreviewState::Idle;
                                this.maybe_start_preview(true, window, cx);
                            })),
                    )
                    .into_any_element(),
            ),
            PreviewState::Ready {
                preview, selected, ..
            } => {
                let selected_bytes: u64 = preview
                    .files
                    .iter()
                    .filter(|f| selected.contains(&f.index))
                    .map(|f| f.length)
                    .fold(0u64, u64::saturating_add);
                let rows: Vec<AnyElement> = preview
                    .files
                    .iter()
                    .enumerate()
                    .map(|(ix, entry)| {
                        let index = entry.index;
                        let checked = selected.contains(&index);
                        h_flex()
                            .id(ElementId::Name(format!("torrent-file-{index}").into()))
                            .px_3()
                            .py_1p5()
                            .gap_2()
                            .items_center()
                            .justify_between()
                            .when(ix > 0, |d| d.border_t_1().border_color(border))
                            .child(
                                Checkbox::new(SharedString::from(format!("torrent-check-{index}")))
                                    .checked(checked)
                                    .label(entry.path.clone())
                                    .on_change(cx.listener(move |this, on: &bool, _, cx| {
                                        if let PreviewState::Ready { selected, .. } =
                                            &mut this.preview
                                        {
                                            if *on {
                                                selected.insert(index);
                                            } else {
                                                selected.remove(&index);
                                            }
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(format_bytes(entry.length)),
                            )
                            .into_any_element()
                    })
                    .collect();
                Some(
                    v_flex()
                        .gap_1p5()
                        .child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .flex_wrap()
                                .gap_2()
                                .text_xs()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(div().text_color(muted).child(t_args(
                                            "manage.downloads.add.files_selected",
                                            &[("size", &format_bytes(selected_bytes))],
                                        )))
                                        .child(
                                            Button::new("add-files-all")
                                                .outline()
                                                .xsmall()
                                                .rounded(PILL)
                                                .label(t("manage.downloads.add.files_all"))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if let PreviewState::Ready {
                                                        preview,
                                                        selected,
                                                        ..
                                                    } = &mut this.preview
                                                    {
                                                        *selected = preview
                                                            .files
                                                            .iter()
                                                            .map(|f| f.index)
                                                            .collect();
                                                        cx.notify();
                                                    }
                                                })),
                                        )
                                        .child(
                                            Button::new("add-files-none")
                                                .outline()
                                                .xsmall()
                                                .rounded(PILL)
                                                .label(t("manage.downloads.add.files_none"))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if let PreviewState::Ready {
                                                        selected, ..
                                                    } = &mut this.preview
                                                    {
                                                        selected.clear();
                                                        cx.notify();
                                                    }
                                                })),
                                        ),
                                )
                                .when_some(self.active_debrid, |row, provider| {
                                    row.child(self.render_route_switcher(provider, cx))
                                }),
                        )
                        .child(
                            div()
                                .id("torrent-files-list")
                                .max_h(rems(10.5))
                                .overflow_y_scrollbar()
                                .rounded(radius_lg)
                                .bg(surface)
                                .border_1()
                                .border_color(border)
                                .child(v_flex().children(rows)),
                        )
                        .into_any_element(),
                )
            }
        }
    }

    pub(super) fn render_after_download(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let radius_lg = theme.radius_lg;
        let border = irori_ui::surface::hairline_color(cx);
        let surface = theme.secondary;
        let muted = theme.muted_foreground;
        let primary = theme.primary;
        let info = theme.info;
        let warning = theme.warning;
        let success = theme.success;
        let bg = theme.background;
        let auto_extract = self.auto_extract;
        let trash_after = self.delete_archive_after_extract;
        let auto_add = self.auto_add_to_library;

        type CardClickHandler =
            Box<dyn Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App)>;

        let option_card = |id: &'static str,
                           switch_selector: &'static str,
                           tip_id: &'static str,
                           icon: IconName,
                           tint: gpui_kit::Hsla,
                           title: SharedString,
                           help: SharedString,
                           disabled: bool,
                           switch: Switch,
                           on_card_click: Option<CardClickHandler>,
                           cx: &gpui_kit::App| {
            let icon_ink =
                irori_ui::style::legible(tint, &[bg, surface], irori_ui::style::ICON_CONTRAST, cx);
            h_flex()
                .id(id)
                .debug_selector(move || id.to_string())
                .flex_1()
                .min_w(rems(10.))
                .rounded(radius_lg)
                .bg(surface)
                .border_1()
                .border_color(border)
                .px_2p5()
                .py_2()
                .items_center()
                .justify_between()
                .gap_2()
                .when(disabled, |d| d.opacity(0.55))
                .when(!disabled, |d| {
                    d.cursor_pointer()
                        .hover(move |s| s.border_color(primary.opacity(0.5)))
                })
                .when_some(on_card_click, |d, handler| {
                    d.on_click(move |ev, window, cx| handler(ev, window, cx))
                })
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_shrink_0()
                                .w(gpui_kit::px(24.))
                                .h(gpui_kit::px(24.))
                                .rounded_full()
                                .bg(tint.opacity(0.16))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(icon).xsmall().text_color(icon_ink)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .font_medium()
                                .child(title),
                        )
                        .child(crate::common::info_tip(tip_id, help, cx)),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .debug_selector(move || switch_selector.to_string())
                        .child(switch),
                )
        };

        let extract_title = t("manage.downloads.add.option.extract");
        let trash_title = t("manage.downloads.add.option.trash_archive");
        let library_title = t("manage.downloads.add.option.add_library");

        v_flex()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(muted)
                    .child(t("manage.downloads.add.after_download")),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_2()
                    .items_stretch()
                    .child(option_card(
                        "add-opt-extract-card",
                        "add-opt-extract",
                        "add-opt-extract-tip",
                        IconName::PackageOpen,
                        info,
                        extract_title.clone(),
                        t("manage.downloads.add.option.extract_help"),
                        false,
                        Switch::new("add-opt-extract")
                            .small()
                            .checked(auto_extract)
                            .accessibility_label(extract_title)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                cx.stop_propagation();
                                this.auto_extract = *on;
                                cx.notify();
                            })),
                        Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.auto_extract = !this.auto_extract;
                            cx.notify();
                        }))),
                        cx,
                    ))
                    .child(option_card(
                        "add-opt-trash-card",
                        "add-opt-trash",
                        "add-opt-trash-tip",
                        IconName::Trash,
                        warning,
                        trash_title.clone(),
                        t("manage.downloads.add.option.trash_archive_help"),
                        !auto_extract,
                        Switch::new("add-opt-trash")
                            .small()
                            .checked(auto_extract && trash_after)
                            .disabled(!auto_extract)
                            .accessibility_label(trash_title)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                cx.stop_propagation();
                                this.delete_archive_after_extract = *on;
                                cx.notify();
                            })),
                        auto_extract.then(|| {
                            Box::new(cx.listener(|this, _, _, cx| {
                                this.delete_archive_after_extract =
                                    !this.delete_archive_after_extract;
                                cx.notify();
                            })) as CardClickHandler
                        }),
                        cx,
                    ))
                    .child(option_card(
                        "add-opt-add-library-card",
                        "add-opt-add-library",
                        "add-opt-add-library-tip",
                        IconName::LibraryBig,
                        success,
                        library_title.clone(),
                        t("manage.downloads.add.option.add_library_help"),
                        false,
                        Switch::new("add-opt-add-library")
                            .small()
                            .checked(auto_add)
                            .accessibility_label(library_title)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                cx.stop_propagation();
                                this.auto_add_to_library = *on;
                                cx.notify();
                            })),
                        Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.auto_add_to_library = !this.auto_add_to_library;
                            cx.notify();
                        }))),
                        cx,
                    )),
            )
            .into_any_element()
    }
}
