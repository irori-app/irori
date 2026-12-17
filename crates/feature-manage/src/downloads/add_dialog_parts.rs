//! Sub-sections of the `+ Add download` modal: opt-in BitTorrent consent and
//! copyable `aria2c` readiness card, torrent/magnet file picker, and direct
//! `After download` option switches.

use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::util::format_bytes;
use irori_services::Aria2Status;
use irori_ui::components::{CapsuleBtn, RowClickFn, ToggleFn, divided_stack};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::max_h_scroll;
use irori_ui::surface::{icon_halo, surface_box};
use irori_ui::theme::UiColors;

use super::add_dialog::{AddDownloadDialog, PreviewState};

struct OptionCardSpec {
    id: &'static str,
    switch_id: &'static str,
    tip_id: &'static str,
    icon: IconName,
    tint: Hsla,
    title: SharedString,
    help: SharedString,
    checked: bool,
    disabled: bool,
    on_switch: ToggleFn,
    on_card_click: Option<RowClickFn>,
}

fn option_card(spec: OptionCardSpec, cx: &App) -> AnyElement {
    let OptionCardSpec {
        id,
        switch_id,
        tip_id,
        icon,
        tint,
        title,
        help,
        checked,
        disabled,
        on_switch,
        on_card_click,
    } = spec;
    let c = UiColors::of(cx);
    let sw = Switch::new(switch_id)
        .small()
        .checked(checked)
        .disabled(disabled)
        .accessibility_label(title.clone())
        .on_click(move |on, window, cx| on_switch(on, window, cx));
    h_flex()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex_1()
        .min_w(rems(10.))
        .rounded(cx.theme().radius_lg)
        .bg(c.secondary)
        .border_1()
        .border_color(c.hairline)
        .px_2p5()
        .py_2()
        .items_center()
        .justify_between()
        .gap_2()
        .when(disabled, |d| d.opacity(0.55))
        .when(!disabled, |d| {
            d.cursor_pointer()
                .hover(move |s| s.border_color(c.primary.opacity(0.5)))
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
                .child(icon_halo(icon, tint, rems(1.5), cx))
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
                .debug_selector(move || switch_id.to_string())
                .child(sw),
        )
        .into_any_element()
}

impl AddDownloadDialog {
    pub(super) fn render_bt_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.is_bt_source() || self.using_debrid() {
            return None;
        }
        let c = UiColors::of(cx);
        let theme = cx.theme();
        let (radius_lg, radius) = (theme.radius_lg, theme.radius);
        let mono = theme.mono_font_family.clone();

        if !self.bittorrent_enabled(cx) {
            if self.active_debrid.is_none() {
                return Some(self.render_bt_choice_tiles(cx));
            }
            return Some(
                surface_box(cx)
                    .flex()
                    .flex_col()
                    .p_3()
                    .gap_2p5()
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
                                            .text_color(c.muted)
                                            .child(t("manage.downloads.add.bt.consent")),
                                    ),
                            )
                            .when_some(self.active_debrid, |row, provider| {
                                row.child(self.render_route_switcher(provider, cx))
                            }),
                    )
                    .child(h_flex().justify_end().child(CapsuleBtn {
                        on_click: Some(Box::new(
                            cx.listener(|this, _, _, cx| this.enable_bittorrent(cx)),
                        )),
                        ..CapsuleBtn::primary("add-bt-enable", t("manage.downloads.add.bt.enable"))
                    }))
                    .into_any_element(),
            );
        }
        if self.checking_aria2 {
            return Some(
                surface_box(cx)
                    .flex()
                    .items_center()
                    .p_3()
                    .gap_2p5()
                    .child(Spinner::new().small())
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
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
                surface_box(cx)
                    .flex()
                    .items_center()
                    .justify_between()
                    .p_3()
                    .gap_3()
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
                                    .text_color(c.muted)
                                    .child(t("manage.downloads.add.bt.aria2_update_body")),
                            ),
                    )
                    .child(CapsuleBtn {
                        loading: self.installing_aria2,
                        disabled: self.installing_aria2,
                        on_click: Some(Box::new(
                            cx.listener(|this, _, window, cx| this.install_aria2(window, cx)),
                        )),
                        ..CapsuleBtn::outline(
                            "add-aria2-update",
                            t("manage.downloads.add.bt.update_aria2"),
                        )
                    })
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
        let (can_auto, can_terminal, copied) =
            (*can_auto_install, *can_open_terminal, self.aria2_copied);
        let command = install_command.clone();
        let hint = install_hint.clone();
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
                .bg(c.secondary)
                .border_1()
                .border_color(c.warning.opacity(0.45))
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
                                .child(
                                    div().pt_0p5().flex_shrink_0().child(
                                        Icon::new(IconName::CircleAlert)
                                            .small()
                                            .text_color(c.warning),
                                    ),
                                )
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_0p5()
                                        .child(div().text_xs().font_semibold().child(t(
                                            "manage.downloads.add.bt.aria2_missing_title",
                                        )))
                                        .child(div().text_xs().text_color(c.muted).child(body)),
                                ),
                        )
                        .when_some(self.active_debrid, |row, provider| {
                            row.child(self.render_route_switcher(provider, cx))
                        }),
                )
                .when(!can_auto, |box_el| {
                    box_el.when_some(command.clone(), |box_el, cmd| {
                        let (box_cmd, btn_cmd) = (cmd.clone(), cmd.clone());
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
                                .bg(c.bg)
                                .border_1()
                                .border_color(c.hairline)
                                .hover(move |s| s.border_color(c.primary))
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
                                        .text_color(c.fg)
                                        .child(cmd),
                                )
                                .child(CapsuleBtn {
                                    debug_id: Some("add-aria2-copy".into()),
                                    size: Size::XSmall,
                                    icon: Some(if copied {
                                        IconName::Check
                                    } else {
                                        IconName::Copy
                                    }),
                                    on_click: Some(Box::new(cx.listener(
                                        move |this, _, window, cx| {
                                            this.copy_aria2_command(&btn_cmd, window, cx);
                                        },
                                    ))),
                                    ..CapsuleBtn::outline(
                                        "add-aria2-copy",
                                        if copied {
                                            t("manage.updates.irori_copied")
                                        } else {
                                            t("manage.downloads.add.bt.copy")
                                        },
                                    )
                                }),
                        )
                    })
                })
                .child(
                    h_flex()
                        .items_center()
                        .flex_wrap()
                        .gap_2()
                        .when(can_auto, |row| {
                            row.child(CapsuleBtn {
                                loading: self.installing_aria2,
                                disabled: self.installing_aria2,
                                on_click: Some(Box::new(cx.listener(|this, _, window, cx| {
                                    this.install_aria2(window, cx)
                                }))),
                                ..CapsuleBtn::primary(
                                    "add-aria2-install",
                                    t("manage.downloads.add.bt.install_aria2"),
                                )
                            })
                        })
                        .when(!can_auto, |row| {
                            row.when_some(can_terminal.then_some(command).flatten(), |row, cmd| {
                                row.child(CapsuleBtn {
                                    debug_id: Some("add-aria2-open-terminal".into()),
                                    icon: Some(IconName::Terminal),
                                    on_click: Some(Box::new(cx.listener(
                                        move |this, _, window, cx| {
                                            this.open_aria2_in_terminal(cmd.clone(), window, cx);
                                        },
                                    ))),
                                    ..CapsuleBtn::outline(
                                        "add-aria2-open-terminal",
                                        t("manage.downloads.add.bt.open_terminal"),
                                    )
                                })
                            })
                            .child(CapsuleBtn {
                                on_click: Some(Box::new(cx.listener(|this, _, window, cx| {
                                    this.check_aria2_status(window, cx)
                                }))),
                                ..CapsuleBtn::outline(
                                    "add-aria2-recheck",
                                    t("manage.downloads.add.bt.check_again"),
                                )
                            })
                            .when_some(
                                self.active_debrid,
                                |row, provider| {
                                    row.child(CapsuleBtn {
                                        icon: Some(IconName::CloudDownload),
                                        on_click: Some(Box::new(cx.listener(
                                            move |this, _, window, cx| {
                                                this.set_transport(
                                                    irori_services::WebDownloadTransport::Debrid(
                                                        provider,
                                                    ),
                                                    window,
                                                    cx,
                                                );
                                            },
                                        ))),
                                        ..CapsuleBtn::ghost(
                                            "add-aria2-use-debrid",
                                            t_args(
                                                "manage.downloads.add.debrid.use_provider",
                                                &[("provider", provider.display_name())],
                                            ),
                                        )
                                    })
                                },
                            )
                        }),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_preview(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = UiColors::of(cx);
        let radius_lg = cx.theme().radius_lg;
        match &self.preview {
            PreviewState::Idle => None,
            PreviewState::Loading { is_magnet, .. } => Some(
                surface_box(cx)
                    .flex()
                    .p_3()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_2p5()
                            .items_center()
                            .min_w_0()
                            .child(Spinner::new().small())
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .truncate()
                                    .child(if *is_magnet {
                                        t("manage.downloads.add.magnet.reading")
                                    } else {
                                        t("manage.downloads.add.torrent.reading")
                                    }),
                            ),
                    )
                    .child(CapsuleBtn {
                        size: Size::XSmall,
                        on_click: Some(Box::new(
                            cx.listener(|this, _, _, cx| this.cancel_preview(cx)),
                        )),
                        ..CapsuleBtn::outline("add-preview-cancel", t("manage.downloads.cancel"))
                    })
                    .into_any_element(),
            ),
            PreviewState::Error { message, .. } => Some(
                surface_box(cx)
                    .flex()
                    .p_3()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .border_color(c.danger.opacity(0.4))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(c.danger)
                            .line_clamp(2)
                            .child(message.clone()),
                    )
                    .child(CapsuleBtn {
                        size: Size::XSmall,
                        on_click: Some(Box::new(cx.listener(|this, _, window, cx| {
                            this.preview = PreviewState::Idle;
                            this.maybe_start_preview(true, window, cx);
                        }))),
                        ..CapsuleBtn::outline(
                            "add-preview-retry",
                            t("manage.downloads.history.retry"),
                        )
                    })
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
                    .map(|entry| {
                        let index = entry.index;
                        let checked = selected.contains(&index);
                        h_flex()
                            .id(ElementId::Name(format!("torrent-file-{index}").into()))
                            .px_3()
                            .py_1p5()
                            .gap_2()
                            .items_center()
                            .justify_between()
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
                                    .text_color(c.muted)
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
                                        .child(div().text_color(c.muted).child(t_args(
                                            "manage.downloads.add.files_selected",
                                            &[("size", &format_bytes(selected_bytes))],
                                        )))
                                        .child(CapsuleBtn {
                                            size: Size::XSmall,
                                            on_click: Some(Box::new(cx.listener(
                                                |this, _, _, cx| {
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
                                                },
                                            ))),
                                            ..CapsuleBtn::outline(
                                                "add-files-all",
                                                t("manage.downloads.add.files_all"),
                                            )
                                        })
                                        .child(CapsuleBtn {
                                            size: Size::XSmall,
                                            on_click: Some(Box::new(cx.listener(
                                                |this, _, _, cx| {
                                                    if let PreviewState::Ready {
                                                        selected, ..
                                                    } = &mut this.preview
                                                    {
                                                        selected.clear();
                                                        cx.notify();
                                                    }
                                                },
                                            ))),
                                            ..CapsuleBtn::outline(
                                                "add-files-none",
                                                t("manage.downloads.add.files_none"),
                                            )
                                        }),
                                )
                                .when_some(self.active_debrid, |row, provider| {
                                    row.child(self.render_route_switcher(provider, cx))
                                }),
                        )
                        .child(
                            max_h_scroll(
                                "torrent-files-list",
                                rems(10.5),
                                div().w_full().child(divided_stack(rows, cx)),
                            )
                            .rounded(radius_lg)
                            .bg(c.secondary)
                            .border_1()
                            .border_color(c.hairline),
                        )
                        .into_any_element(),
                )
            }
        }
    }

    pub(super) fn render_after_download(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let auto_extract = self.auto_extract;
        v_flex()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(c.muted)
                    .child(t("manage.downloads.add.after_download")),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_2()
                    .items_stretch()
                    .child(option_card(
                        OptionCardSpec {
                            id: "add-opt-extract-card",
                            switch_id: "add-opt-extract",
                            tip_id: "add-opt-extract-tip",
                            icon: IconName::PackageOpen,
                            tint: c.info,
                            title: t("manage.downloads.add.option.extract"),
                            help: t("manage.downloads.add.option.extract_help"),
                            checked: auto_extract,
                            disabled: false,
                            on_switch: Box::new(cx.listener(|this, on: &bool, _, cx| {
                                cx.stop_propagation();
                                this.auto_extract = *on;
                                cx.notify();
                            })),
                            on_card_click: Some(Box::new(cx.listener(|this, _, _, cx| {
                                this.auto_extract = !this.auto_extract;
                                cx.notify();
                            }))),
                        },
                        cx,
                    ))
                    .child(option_card(
                        OptionCardSpec {
                            id: "add-opt-trash-card",
                            switch_id: "add-opt-trash",
                            tip_id: "add-opt-trash-tip",
                            icon: IconName::Trash,
                            tint: c.warning,
                            title: t("manage.downloads.add.option.trash_archive"),
                            help: t("manage.downloads.add.option.trash_archive_help"),
                            checked: auto_extract && self.delete_archive_after_extract,
                            disabled: !auto_extract,
                            on_switch: Box::new(cx.listener(|this, on: &bool, _, cx| {
                                cx.stop_propagation();
                                this.delete_archive_after_extract = *on;
                                cx.notify();
                            })),
                            on_card_click: auto_extract.then(|| {
                                Box::new(cx.listener(|this, _, _, cx| {
                                    this.delete_archive_after_extract =
                                        !this.delete_archive_after_extract;
                                    cx.notify();
                                })) as RowClickFn
                            }),
                        },
                        cx,
                    ))
                    .child(option_card(
                        OptionCardSpec {
                            id: "add-opt-add-library-card",
                            switch_id: "add-opt-add-library",
                            tip_id: "add-opt-add-library-tip",
                            icon: IconName::LibraryBig,
                            tint: c.success,
                            title: t("manage.downloads.add.option.add_library"),
                            help: t("manage.downloads.add.option.add_library_help"),
                            checked: self.auto_add_to_library,
                            disabled: false,
                            on_switch: Box::new(cx.listener(|this, on: &bool, _, cx| {
                                cx.stop_propagation();
                                this.auto_add_to_library = *on;
                                cx.notify();
                            })),
                            on_card_click: Some(Box::new(cx.listener(|this, _, _, cx| {
                                this.auto_add_to_library = !this.auto_add_to_library;
                                cx.notify();
                            }))),
                        },
                        cx,
                    )),
            )
            .into_any_element()
    }
}
