//! External launcher importer detail canvas.

use super::*;

impl AccountsView {
    /// Render the right-hand detail canvas for an external launcher importer.
    pub(in crate::accounts) fn render_importer_detail(
        &self,
        launcher: ExternalLauncher,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let hairline = irori_ui::surface::hairline_color(cx);
        let accent = theme.primary;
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

        let import_btn_id = format!("importer-run-{}", launcher.id());
        let import_btn = Button::new(ElementId::Name(import_btn_id.clone().into()))
            .debug_selector(move || import_btn_id.clone())
            .small()
            .primary()
            .rounded(PILL)
            .icon(IconName::Download)
            .label(if importing {
                t("manage.importers.importing")
            } else {
                t("manage.importers.import_now")
            })
            .loading(importing)
            .disabled(!probe.detected || importing)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.run_importer(launcher, window, cx);
            }));

        let hero =
            div()
                .id(ElementId::Name(
                    format!("importer-detail-hero-{}", launcher.id()).into(),
                ))
                .debug_selector(move || format!("importer-detail-{}", launcher.id()))
                .relative()
                .overflow_hidden()
                .w_full()
                .rounded(rems(1.0))
                .border_1()
                .border_color(if probe.detected {
                    accent.opacity(0.28)
                } else {
                    hairline
                })
                .bg(theme.group_box)
                .shadow(irori_ui::surface::elevation_shadow(cx))
                .p_5()
                .child(div().absolute().top_0().left_0().right_0().h(rems(0.2)).bg(
                    if probe.detected {
                        accent.opacity(0.55)
                    } else {
                        hairline
                    },
                ))
                .child(
                    div()
                        .absolute()
                        .right(rems(-1.2))
                        .top(rems(-1.5))
                        .text_color(accent.opacity(0.055))
                        .child(launcher.icon().size(rems(9.5))),
                )
                .child(
                    h_flex()
                        .relative()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w(rems(16.))
                                .items_center()
                                .gap_3p5()
                                .child(
                                    div()
                                        .w(rems(3.5))
                                        .h(rems(3.5))
                                        .rounded(rems(0.85))
                                        .bg(if probe.detected {
                                            accent.opacity(0.14)
                                        } else {
                                            theme.background
                                        })
                                        .border_1()
                                        .border_color(if probe.detected {
                                            accent.opacity(0.32)
                                        } else {
                                            hairline
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .flex_shrink_0()
                                        .child(launcher.icon().size(rems(1.75)).text_color(
                                            if probe.detected {
                                                theme.foreground
                                            } else {
                                                muted
                                            },
                                        )),
                                )
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_1()
                                        .child(
                                            h_flex()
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
                                                .child(state_pill),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(muted)
                                                .child(launcher.blurb()),
                                        ),
                                ),
                        )
                        .child(import_btn),
                );

        let sync_switch_id = format!("importer-autosync-{}", launcher.id());
        let auto_sync_card = card(cx)
            .p_4()
            .gap_3()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(t("manage.importers.auto_sync_title")),
                    )
                    .when(launcher.supports_auto_sync(), |row| {
                        row.child(
                            div().debug_selector(move || sync_switch_id.clone()).child(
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
            )
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(if launcher.supports_auto_sync() {
                        t("manage.importers.auto_sync_hint")
                    } else {
                        t("manage.importers.auto_sync_unsupported")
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
            .map(|dir| {
                Button::new(ElementId::Name(
                    format!("importer-folder-open-{}", launcher.id()).into(),
                ))
                .small()
                .outline()
                .rounded(PILL)
                .icon(IconName::FolderOpen)
                .label(t("manage.accounts.folder.open"))
                .on_click(move |_, _, cx| cx.reveal_path(&dir))
            });
        let change_btn_id = format!("importer-folder-change-{}", launcher.id());
        let change_dir_btn = Button::new(ElementId::Name(change_btn_id.clone().into()))
            .debug_selector(move || change_btn_id.clone())
            .small()
            .outline()
            .rounded(PILL)
            .icon(IconName::FolderSearch)
            .label(t("manage.accounts.folder.change"))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.pick_importer_folder(launcher, window, cx);
            }));
        let reset_btn_id = format!("importer-folder-reset-{}", launcher.id());
        let reset_dir_btn = probe.is_custom.then(|| {
            Button::new(ElementId::Name(reset_btn_id.clone().into()))
                .debug_selector(move || reset_btn_id.clone())
                .small()
                .ghost()
                .rounded(PILL)
                .label(t("manage.accounts.folder.reset"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.reset_importer_folder(launcher, window, cx);
                }))
        });

        let data_folder_card = card(cx)
            .p_4()
            .gap_3()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(t("manage.accounts.folder.data_title")),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .children(open_dir_btn)
                            .child(change_dir_btn)
                            .children(reset_dir_btn),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2p5()
                    .px_3()
                    .py_2p5()
                    .rounded(theme.radius)
                    .bg(theme.background)
                    .border_1()
                    .border_color(hairline)
                    .child(
                        Icon::new(IconName::FolderOpen)
                            .small()
                            .text_color(muted)
                            .flex_shrink_0(),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(div().text_sm().font_medium().truncate().child(path_text))
                            .child(div().text_xs().text_color(muted).child(if probe.is_custom {
                                t("manage.importers.folder_custom_source")
                            } else {
                                t("manage.accounts.folder.data_source")
                            })),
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
                    .items_start()
                    .gap_4()
                    .child(div().flex_1().min_w(rems(19.)).child(auto_sync_card))
                    .child(div().flex_1().min_w(rems(18.)).child(data_folder_card)),
            )
            .into_any_element()
    }
}
