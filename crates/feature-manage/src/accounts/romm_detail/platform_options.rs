//! Expandable per-platform options under each RomM platform row: the
//! platform's own download folder and unpacking of single `.zip` downloads.
//!
//! A platform folder is used as-is by `irori-emulation` (no `<system>/`
//! subfolder), while platforms without one keep downloading into
//! `<global RomM folder>/<system>/`; the panel shows whichever applies. PC
//! games go to the install folder of added games.

use gpui_kit::assets::IconName;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, SharedString, Styled as _, Window, div, rems,
};
use irori_core::Runner;
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::emulation::RommPlatformConfig;
use irori_ui::theme::UiColors;

use crate::common::info_tip;

use super::super::model::shorten_home_path;
use super::RommDetailPanel;
use super::sections::PC_GAMES;

impl RommDetailPanel {
    pub(super) fn toggle_platform_options(&mut self, platform_id: u64, cx: &mut Context<Self>) {
        if !self.expanded_platforms.remove(&platform_id) {
            self.expanded_platforms.insert(platform_id);
        }
        cx.notify();
    }

    /// Chevron that expands or collapses a platform row's options.
    pub(super) fn platform_options_toggle(
        &self,
        platform_id: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let expanded = self.expanded_platforms.contains(&platform_id);
        let label = t("manage.romm.platforms.options");
        let id: SharedString = format!("romm-platform-options-{platform_id}").into();
        CapsuleBtn {
            debug_id: Some(id.clone()),
            icon: Some(if expanded {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            }),
            tooltip: Some(label.clone()),
            a11y_label: Some(label),
            on_click: Some(Box::new(cx.listener(move |this, _, _, cx| {
                this.toggle_platform_options(platform_id, cx);
            }))),
            ..CapsuleBtn::new(ElementId::Name(id), CapsuleBtnVariant::Ghost)
        }
        .into_any_element()
    }

    /// Options panel shown under an expanded platform row.
    pub(super) fn render_platform_options(
        &self,
        platform: &RommPlatformConfig,
        app: &irori_settings_schema::AppSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pid = platform.platform_id;
        let custom = platform
            .download_folder
            .as_deref()
            .map(str::trim)
            .filter(|folder| !folder.is_empty())
            .map(irori_core::paths::expand_home);
        let is_custom = custom.is_some();
        let pc_games = platform.system_id.as_deref() == Some(PC_GAMES);
        let effective = custom.unwrap_or_else(|| {
            if pc_games {
                return irori_core::paths::expand_home(&app.install_folder(&Runner::Sideload));
            }
            let global = app.effective_romm_download_folder();
            match platform.system_id.as_deref() {
                Some(system) => global.join(system),
                None => global,
            }
        });
        let source = if is_custom {
            t("manage.romm.platforms.folder_custom")
        } else if pc_games {
            t("manage.accounts.folder.default_source")
        } else {
            t("manage.romm.platforms.folder_global")
        };
        let c = UiColors::of(cx);
        let reveal_target = effective.clone();

        let folder_row = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(
                div()
                    .w(rems(5.0))
                    .flex_shrink_0()
                    .text_sm()
                    .text_color(c.muted)
                    .child(t("manage.romm.platforms.folder")),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w(rems(10.0))
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .min_w_0()
                            .truncate()
                            .child(shorten_home_path(&effective)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .min_w_0()
                            .truncate()
                            .child(source),
                    ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .child(CapsuleBtn {
                        icon: Some(IconName::FolderOpen),
                        tooltip: Some(t("manage.accounts.folder.open")),
                        a11y_label: Some(t("manage.accounts.folder.open")),
                        on_click: Some(Box::new(move |_, _, cx| cx.reveal_path(&reveal_target))),
                        ..CapsuleBtn::new(
                            ElementId::Name(format!("romm-platform-open-{pid}").into()),
                            CapsuleBtnVariant::Ghost,
                        )
                    })
                    .child(CapsuleBtn {
                        size: Size::Medium,
                        label: Some(if is_custom {
                            t("manage.accounts.folder.change")
                        } else {
                            t("manage.romm.platforms.folder_choose")
                        }),
                        on_click: Some(Box::new(cx.listener(move |this, _, window, cx| {
                            this.pick_platform_folder(pid, window, cx);
                        }))),
                        ..CapsuleBtn::new(
                            ElementId::Name(format!("romm-platform-pick-{pid}").into()),
                            CapsuleBtnVariant::Outline,
                        )
                    })
                    .when(is_custom, |row| {
                        row.child(CapsuleBtn {
                            size: Size::Medium,
                            label: Some(t("manage.accounts.folder.reset")),
                            on_click: Some(Box::new(cx.listener(move |this, _, window, cx| {
                                this.update_platform(pid, |p| p.download_folder = None, window, cx);
                            }))),
                            ..CapsuleBtn::new(
                                ElementId::Name(format!("romm-platform-reset-{pid}").into()),
                                CapsuleBtnVariant::Ghost,
                            )
                        })
                    }),
            );

        let extract_row = h_flex()
            .w_full()
            .items_center()
            .gap_2p5()
            .min_h(rems(2.0))
            .child(
                Switch::new(ElementId::Name(
                    format!("romm-platform-extract-{pid}").into(),
                ))
                .checked(platform.auto_extract)
                .on_click(cx.listener(move |this, checked: &bool, window, cx| {
                    let next = *checked;
                    this.update_platform(pid, |p| p.auto_extract = next, window, cx);
                })),
            )
            .child(
                div()
                    .min_w_0()
                    .text_sm()
                    .truncate()
                    .child(t("manage.romm.platforms.auto_extract")),
            )
            .child(info_tip(
                format!("romm-platform-extract-tip-{pid}"),
                t("manage.romm.platforms.auto_extract_tip"),
                cx,
            ));

        v_flex()
            .id(ElementId::Name(format!("romm-platform-panel-{pid}").into()))
            .debug_selector(move || format!("romm-platform-panel-{pid}"))
            .w_full()
            .gap_2()
            // Lines the panel up with the platform name, past the switch.
            .pl(rems(3.6))
            .pr_3p5()
            .py_2p5()
            .bg(c.secondary)
            .child(folder_row)
            // PC games are always unpacked.
            .when(!pc_games, |panel| panel.child(extract_row))
            .into_any_element()
    }

    fn pick_platform_folder(
        &mut self,
        platform_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = crate::emulation_store(cx)
            .and_then(|emu| {
                emu.romm_status()
                    .platforms
                    .into_iter()
                    .find(|p| p.platform_id == platform_id)
            })
            .map(|p| p.name)
            .unwrap_or_default();
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t_args(
                "manage.romm.platforms.folder_prompt",
                &[("platform", &name)],
            )),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(folder) = paths.into_iter().next() else {
                return;
            };
            let folder = folder.to_string_lossy().into_owned();
            let _ = this.update_in(cx, |this, window, cx| {
                this.update_platform(
                    platform_id,
                    move |p| p.download_folder = Some(folder),
                    window,
                    cx,
                );
            });
        })
        .detach();
    }
}
