//! External launcher importer detail canvas.

use gpui_kit::component::{Disableable as _, Size};
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant};
use irori_ui::theme::UiColors;

use super::super::widgets::{card_header, card_title, inner_row};
use super::*;

impl AccountsView {
    /// Render the right-hand detail canvas for an external launcher importer.
    pub(in crate::accounts) fn render_importer_detail(
        &self,
        launcher: ExternalLauncher,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let probe = self.importers.get(&launcher).cloned().unwrap_or_default();
        let app = models(cx).settings.read(cx).app.clone();
        let auto_sync = launcher.auto_sync_enabled(&app);
        let importing = self.importing.contains(&launcher);

        let state_pill = if probe.detected {
            status_pill(
                t("manage.importers.state.detected"),
                StatusTone::Connected,
                cx,
            )
        } else {
            status_pill(t("manage.importers.state.not_found"), StatusTone::Muted, cx)
        };

        let import_btn_id: SharedString = format!("importer-run-{}", launcher.id()).into();
        let import_btn = CapsuleBtn {
            debug_id: Some(import_btn_id.clone()),
            label: Some(if importing {
                t("manage.importers.importing")
            } else {
                t("manage.importers.import_now")
            }),
            icon: Some(IconName::Download),
            loading: importing,
            disabled: !probe.detected || importing,
            on_click: Some(Box::new(cx.listener(move |this, _, window, cx| {
                this.run_importer(launcher, window, cx);
            }))),
            ..CapsuleBtn::new(ElementId::Name(import_btn_id), CapsuleBtnVariant::Primary)
        };

        let accent_icon = legible(c.primary, &[c.bg, c.secondary], ICON_CONTRAST, cx);
        let hero =
            h_flex()
                .id(ElementId::Name(
                    format!("importer-detail-hero-{}", launcher.id()).into(),
                ))
                .debug_selector(move || format!("importer-detail-{}", launcher.id()))
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .pb_1()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w(rems(14.))
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .w_10()
                                .h_10()
                                .rounded_full()
                                .bg(if probe.detected {
                                    c.primary.opacity(0.16)
                                } else {
                                    c.secondary
                                })
                                .border_1()
                                .border_color(if probe.detected {
                                    c.primary.opacity(0.45)
                                } else {
                                    c.hairline
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .child(launcher.icon().size(rems(1.3)).text_color(
                                    if probe.detected { accent_icon } else { c.muted },
                                )),
                        )
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xl()
                                        .font_bold()
                                        .truncate()
                                        .child(launcher.display_name()),
                                )
                                .child(state_pill)
                                .child(info_tip(
                                    format!("importer-blurb-{}", launcher.id()),
                                    launcher.blurb(),
                                    cx,
                                )),
                        ),
                )
                .child(import_btn);

        let sync_switch_id = format!("importer-autosync-{}", launcher.id());
        let auto_sync_tip = if launcher.supports_auto_sync() {
            t("manage.importers.auto_sync_hint")
        } else {
            t("manage.importers.auto_sync_unsupported")
        };
        let auto_sync_card = card(cx)
            .h_full()
            .p_4()
            .gap_3()
            .child(card_header(
                card_title(
                    t("manage.importers.auto_sync_title"),
                    Some((
                        format!("importer-autosync-tip-{}", launcher.id()).into(),
                        auto_sync_tip.clone(),
                    )),
                    cx,
                ),
                None,
            ))
            .child(
                inner_row(cx)
                    .flex_1()
                    .flex_nowrap()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2p5()
                            .child(
                                Icon::new(IconName::RefreshCw)
                                    .small()
                                    .text_color(c.muted)
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(c.muted)
                                    .child(auto_sync_tip),
                            ),
                    )
                    .when(launcher.supports_auto_sync(), |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .debug_selector(move || sync_switch_id.clone())
                                .child(
                                    Switch::new(ElementId::Name(
                                        format!("importer-autosync-sw-{}", launcher.id()).into(),
                                    ))
                                    .checked(auto_sync)
                                    .disabled(!probe.detected)
                                    .on_click(cx.listener(
                                        move |this, checked: &bool, _, cx| {
                                            this.toggle_importer_auto_sync(launcher, *checked, cx);
                                        },
                                    )),
                                ),
                        )
                    }),
            );

        let path_text = probe
            .path
            .as_ref()
            .map(|p| shorten_home_path(p))
            .unwrap_or_else(|| t("manage.accounts.folder.not_detected").to_string());
        let open_dir_btn = probe
            .detected
            .then(|| probe.path.clone())
            .flatten()
            .map(|dir| CapsuleBtn {
                size: Size::XSmall,
                icon: Some(IconName::FolderOpen),
                label: Some(t("manage.accounts.folder.open")),
                on_click: Some(Box::new(move |_, _, cx| cx.reveal_path(&dir))),
                ..CapsuleBtn::new(
                    ElementId::Name(format!("importer-folder-open-{}", launcher.id()).into()),
                    CapsuleBtnVariant::Outline,
                )
            });
        let change_btn_id: SharedString =
            format!("importer-folder-change-{}", launcher.id()).into();
        let change_dir_btn = CapsuleBtn {
            debug_id: Some(change_btn_id.clone()),
            size: Size::XSmall,
            icon: Some(IconName::FolderSearch),
            label: Some(t("manage.accounts.folder.change")),
            on_click: Some(Box::new(cx.listener(move |this, _, window, cx| {
                this.pick_importer_folder(launcher, window, cx);
            }))),
            ..CapsuleBtn::new(ElementId::Name(change_btn_id), CapsuleBtnVariant::Outline)
        };
        let reset_dir_btn = probe.is_custom.then(|| {
            let id: SharedString = format!("importer-folder-reset-{}", launcher.id()).into();
            CapsuleBtn {
                debug_id: Some(id.clone()),
                size: Size::XSmall,
                label: Some(t("manage.accounts.folder.reset")),
                on_click: Some(Box::new(cx.listener(move |this, _, window, cx| {
                    this.reset_importer_folder(launcher, window, cx);
                }))),
                ..CapsuleBtn::new(ElementId::Name(id), CapsuleBtnVariant::Ghost)
            }
        });

        let data_folder_card =
            card(cx)
                .h_full()
                .p_4()
                .gap_3()
                .child(card_header(
                    card_title(t("manage.accounts.folder.data_title"), None, cx),
                    Some(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .children(open_dir_btn)
                            .child(change_dir_btn)
                            .children(reset_dir_btn)
                            .into_any_element(),
                    ),
                ))
                .child(
                    inner_row(cx)
                        .flex_1()
                        .justify_start()
                        .gap_2p5()
                        .child(
                            Icon::new(IconName::FolderOpen)
                                .small()
                                .text_color(c.muted)
                                .flex_shrink_0(),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(div().text_sm().font_medium().truncate().child(path_text))
                                .child(div().text_xs().text_color(c.muted).child(
                                    if probe.is_custom {
                                        t("manage.importers.folder_custom_source")
                                    } else {
                                        t("manage.accounts.folder.data_source")
                                    },
                                )),
                        ),
                );

        v_flex()
            .w_full()
            .gap_4()
            .child(hero)
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_stretch()
                    .gap_4()
                    .child(div().flex_1().min_w(rems(19.)).child(auto_sync_card))
                    .child(div().flex_1().min_w(rems(19.)).child(data_folder_card)),
            )
            .into_any_element()
    }
}
