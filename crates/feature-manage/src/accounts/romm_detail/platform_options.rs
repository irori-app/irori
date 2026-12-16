//! Expandable per-platform options under each RomM platform row: the
//! platform's own download folder and unpacking of single `.zip` downloads.
//!
//! A platform folder is used as-is by `irori-emulation` (no `<system>/`
//! subfolder), while platforms without one keep downloading into
//! `<global RomM folder>/<system>/`; the panel shows whichever applies.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, Styled as _, Window, div, rems,
};
use irori_emulation::RommPlatformConfig;
use irori_ui::i18n::{t, t_args};

use crate::common::info_tip;

use super::super::model::shorten_home_path;
use super::RommDetailPanel;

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
        Button::new(ElementId::Name(
            format!("romm-platform-options-{platform_id}").into(),
        ))
        .ghost()
        .small()
        .rounded_full()
        .icon(if expanded {
            IconName::ChevronUp
        } else {
            IconName::ChevronDown
        })
        .debug_selector(move || format!("romm-platform-options-{platform_id}"))
        .tooltip(label.clone())
        .accessibility_label(label)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.toggle_platform_options(platform_id, cx);
        }))
        .into_any_element()
    }

    /// Options panel shown under an expanded platform row.
    pub(super) fn render_platform_options(
        &self,
        platform: &RommPlatformConfig,
        app: &irori_core::AppSettings,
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
        let effective = custom.unwrap_or_else(|| {
            let global = app.effective_romm_download_folder();
            match platform.system_id.as_deref() {
                Some(system) => global.join(system),
                None => global,
            }
        });
        let source = if is_custom {
            t("manage.romm.platforms.folder_custom")
        } else {
            t("manage.romm.platforms.folder_global")
        };
        let muted = cx.theme().muted_foreground;
        let background = cx.theme().secondary;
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
                    .text_color(muted)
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
                            .text_color(muted)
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
                    .child(
                        Button::new(ElementId::Name(format!("romm-platform-open-{pid}").into()))
                            .small()
                            .ghost()
                            .rounded_full()
                            .icon(IconName::FolderOpen)
                            .tooltip(t("manage.accounts.folder.open"))
                            .accessibility_label(t("manage.accounts.folder.open"))
                            .on_click(move |_, _, cx| cx.reveal_path(&reveal_target)),
                    )
                    .child(
                        Button::new(ElementId::Name(format!("romm-platform-pick-{pid}").into()))
                            .outline()
                            .rounded_full()
                            .min_h(rems(2.0))
                            .label(if is_custom {
                                t("manage.accounts.folder.change")
                            } else {
                                t("manage.romm.platforms.folder_choose")
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.pick_platform_folder(pid, window, cx);
                            })),
                    )
                    .when(is_custom, |row| {
                        row.child(
                            Button::new(ElementId::Name(
                                format!("romm-platform-reset-{pid}").into(),
                            ))
                            .ghost()
                            .rounded_full()
                            .min_h(rems(2.0))
                            .label(t("manage.accounts.folder.reset"))
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.update_platform(
                                        pid,
                                        |p| p.download_folder = None,
                                        window,
                                        cx,
                                    );
                                },
                            )),
                        )
                    }),
            );

        let auto_extract = platform.auto_extract;
        let extract_row = h_flex()
            .w_full()
            .items_center()
            .gap_2p5()
            .min_h(rems(2.0))
            .child(
                Switch::new(ElementId::Name(
                    format!("romm-platform-extract-{pid}").into(),
                ))
                .checked(auto_extract)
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
            .bg(background)
            .child(folder_row)
            .child(extract_row)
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
