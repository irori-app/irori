//! External launcher importer detail canvas.

use gpui_kit::App;
use gpui_kit::component::{Disableable as _, Size};
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant};
use irori_ui::theme::UiColors;

use super::super::importers::ImporterProbe;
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

        let (backdrop, _) = super::hero::activity_layers(launcher.icon(), c.primary, None, cx);
        let hero = super::super::widgets::render_source_hero(
            super::super::widgets::SourceHeroSpec {
                id: format!("importer-detail-hero-{}", launcher.id()).into(),
                debug_id: format!("importer-detail-{}", launcher.id()).into(),
                icon: launcher.icon(),
                title: launcher.display_name().into(),
                accent: c.primary,
                is_connected: probe.detected,
                state_pill: state_pill.into_any_element(),
                tip_id: None,
                blurb: launcher.blurb(),
                actions: vec![import_btn.into_any_element()],
                backdrop,
                caption: None,
                caps_row: None,
                kpi_cells: None,
            },
            cx,
        );

        let path_text = probe
            .path
            .as_ref()
            .map(|p| shorten_home_path(p))
            .unwrap_or_else(|| t("manage.accounts.folder.not_detected").to_string());
        let full_path: SharedString = probe
            .path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| path_text.clone())
            .into();
        let show_multi_scummvm =
            launcher == ExternalLauncher::Scummvm && self.scummvm_configs.len() > 1;
        let open_dir_btn = (!show_multi_scummvm)
            .then(|| probe.detected.then(|| probe.path.clone()).flatten())
            .flatten()
            .map(|dir| CapsuleBtn {
                size: Size::Small,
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
            size: Size::Small,
            icon: Some(IconName::FolderSearch),
            label: Some(t("manage.accounts.folder.change")),
            on_click: Some(Box::new(cx.listener(move |this, _, window, cx| {
                this.pick_importer_folder(launcher, window, cx);
            }))),
            ..CapsuleBtn::new(
                ElementId::Name(change_btn_id),
                if probe.detected {
                    CapsuleBtnVariant::Outline
                } else {
                    CapsuleBtnVariant::Primary
                },
            )
        };
        let reset_dir_btn = probe.is_custom.then(|| {
            let id: SharedString = format!("importer-folder-reset-{}", launcher.id()).into();
            CapsuleBtn {
                debug_id: Some(id.clone()),
                size: Size::Small,
                icon: Some(IconName::RotateCcw),
                label: Some(t("manage.accounts.folder.reset")),
                on_click: Some(Box::new(cx.listener(move |this, _, window, cx| {
                    this.reset_importer_folder(launcher, window, cx);
                }))),
                ..CapsuleBtn::new(ElementId::Name(id), CapsuleBtnVariant::Ghost)
            }
        });

        let folder_body: AnyElement = if show_multi_scummvm {
            self.render_scummvm_config_rows(cx)
        } else {
            inner_row(cx)
                .id("importer-location")
                .tooltip(move |window, cx| plain_tooltip(full_path.clone(), window, cx))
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
                        .child(
                            div()
                                .text_xs()
                                .text_color(c.muted)
                                .child(if probe.is_custom {
                                    t("manage.importers.folder_custom_source")
                                } else {
                                    t("manage.accounts.folder.data_source")
                                }),
                        ),
                )
                .into_any_element()
        };

        let data_folder_card = card(cx)
            .w_full()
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
            .child(folder_body);

        let cards_row = if launcher.supports_auto_sync() {
            let auto_sync_card = self.render_auto_sync_card(launcher, &probe, auto_sync, cx);
            super::super::widgets::source_columns(data_folder_card, auto_sync_card)
                .into_any_element()
        } else {
            div().w_full().child(data_folder_card).into_any_element()
        };

        v_flex()
            .w_full()
            .gap_4()
            .child(hero)
            .child(cards_row)
            .into_any_element()
    }

    fn render_auto_sync_card(
        &self,
        launcher: ExternalLauncher,
        probe: &ImporterProbe,
        auto_sync: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let sync_switch_id = format!("importer-autosync-{}", launcher.id());
        let auto_sync_tip = t("manage.importers.auto_sync_hint");
        card(cx)
            .w_full()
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
                    .child(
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
                    ),
            )
            .into_any_element()
    }

    fn render_scummvm_config_rows(&self, cx: &App) -> AnyElement {
        let mono = cx.theme().mono_font_family.clone();
        v_flex()
            .w_full()
            .gap_2()
            .children(self.scummvm_configs.iter().enumerate().map(|(ix, loc)| {
                let source_label = match loc.source {
                    irori_extras::scummvm_import::ScummvmConfigSource::System => {
                        t("manage.scummvm_import.source.system")
                    }
                    irori_extras::scummvm_import::ScummvmConfigSource::Flatpak => {
                        t("manage.scummvm_import.source.flatpak")
                    }
                    irori_extras::scummvm_import::ScummvmConfigSource::Custom => {
                        t("manage.scummvm_import.source.custom")
                    }
                };
                let tone = if ix == 0 {
                    StatusTone::Connected
                } else {
                    StatusTone::Muted
                };
                let reveal_dir = loc
                    .path
                    .parent()
                    .map(std::path::Path::to_path_buf)
                    .unwrap_or_else(|| loc.path.clone());
                let open_btn = CapsuleBtn {
                    size: Size::Small,
                    icon: Some(IconName::FolderOpen),
                    label: Some(t("manage.accounts.folder.open")),
                    on_click: Some(Box::new(move |_, _, cx| cx.reveal_path(&reveal_dir))),
                    ..CapsuleBtn::new(
                        ElementId::Name(format!("scummvm-cfg-open-{ix}").into()),
                        CapsuleBtnVariant::Outline,
                    )
                };
                inner_row(cx)
                    .w_full()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(status_pill(source_label, tone, cx))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .truncate()
                                    .child(shorten_home_path(&loc.path)),
                            ),
                    )
                    .child(open_btn)
            }))
            .into_any_element()
    }
}
