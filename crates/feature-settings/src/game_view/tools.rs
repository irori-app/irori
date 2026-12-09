//! Prefix maintenance tools (`Tools`) and graphics shader/HDR (`ReShade`)
//! sections of `GameSettingsView`.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement, ParentElement as _, PathPromptOptions,
    SharedString, Styled as _, Window, div,
};
use irori_core::{InstallPlatform, OpContext};
use irori_runtime::{DxTool, Target};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use super::GameSettingsView;
use crate::widgets::{
    CAPSULE_RADIUS, RowState, SegmentedOption, capsule_choice, field_row, group_header,
    group_panel, muted,
};

/// Prefix tools offered for Windows games managed by Irori.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Tool {
    Winecfg,
    Regedit,
    Winetricks,
    RunExe,
    KillPrefix,
    /// Install (`true`) or remove a DLL tool in the prefix.
    Dx(DxTool, bool),
}

impl GameSettingsView {
    pub(super) fn run_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        if tool == Tool::RunExe {
            let rx = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(t("settings.tools.run_exe.prompt")),
            });
            cx.spawn_in(window, async move |this, cx| {
                if let Ok(Ok(Some(paths))) = rx.await
                    && let Some(exe) = paths.into_iter().next()
                {
                    this.update_in(cx, |this, window, cx| {
                        this.start_tool(
                            Tool::RunExe,
                            vec![exe.to_string_lossy().into_owned()],
                            window,
                            cx,
                        )
                    })
                    .ok();
                }
            })
            .detach();
            return;
        }
        let argv = match tool {
            Tool::Winecfg => vec!["winecfg".to_string()],
            Tool::Regedit => vec!["regedit".to_string()],
            _ => Vec::new(),
        };
        self.start_tool(tool, argv, window, cx);
    }

    fn open_prefix_folder(&self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let Some(game) = b.game(&self.id) else {
            return;
        };
        let prefix =
            irori_runtime::prefix_path(&b.settings.app(), &b.settings.game(&self.id), &game);
        let task = irori_ui::state::run_infallible(cx, async move {
            irori_core::task::spawn_blocking(move || {
                let pfx = prefix.join("pfx");
                if pfx.is_dir() {
                    Some(pfx)
                } else if prefix.is_dir() {
                    Some(prefix)
                } else {
                    None
                }
            })
            .await
            .ok()
            .flatten()
        });
        cx.spawn_in(window, async move |_, cx| {
            let found = task.await.flatten();
            let _ = cx.update(|window, cx| match found {
                Some(dir) => cx.open_with_system(&dir),
                None => window.push_notification(
                    Notification::info(t("settings.tools.open_prefix.missing")),
                    cx,
                ),
            });
        })
        .detach();
    }

    pub(super) fn start_tool(
        &mut self,
        tool: Tool,
        argv: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.running.insert(tool) {
            return;
        }
        let done: Option<SharedString> = match tool {
            Tool::Dx(dx, true) => Some(t_args(
                "settings.tools.dx.installed",
                &[("tool", dx.label())],
            )),
            Tool::Dx(dx, false) => {
                Some(t_args("settings.tools.dx.removed", &[("tool", dx.label())]))
            }
            _ => None,
        };
        let b = backend(cx);
        let id = self.id.clone();
        let missing = t("settings.error.game_missing");
        let task = irori_ui::run(cx, async move {
            match tool {
                Tool::Winetricks => b.winetricks(&id, Vec::new()).await.map(|_| ()),
                Tool::KillPrefix => irori_runtime::kill_prefix(&b.settings.game(&id)).await,
                Tool::Dx(dx, enable) => {
                    let game = b.game(&id).ok_or_else(|| anyhow::anyhow!("{missing}"))?;
                    let target = Target {
                        id: &id,
                        game: &game,
                        platform: game
                            .installed_platform()
                            .unwrap_or(InstallPlatform::Windows),
                    };
                    Box::pin(irori_runtime::set_dx_tool(
                        &b.settings.app(),
                        &b.settings.game(&id),
                        target,
                        dx,
                        enable,
                        OpContext::detached(),
                    ))
                    .await
                }
                _ => b.run_in_prefix(&id, argv).await.map(|_| ()),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.running.remove(&tool);
                match result {
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}")).title(t("settings.tools.failed")),
                        cx,
                    ),
                    Ok(()) => {
                        if let Some(done) = done {
                            window.push_notification(Notification::success(done), cx);
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Dedicated Upscaling section: OptiScaler + (on Linux) Goverlay-style
    /// Frame Interpolation (`lsfg-vk`, `MAKO`, NVIDIA Smooth Motion).
    pub(super) fn render_upscaling(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(frame_gen) = &self.frame_gen else {
            return self.form.clone().into_any_element();
        };
        let has_optiscaler = self.supports_graphics_mods(cx);
        if !has_optiscaler {
            return frame_gen.clone().into_any_element();
        }
        let active = self.upscaling_tab;
        let tabs = [
            SegmentedOption {
                id: ElementId::Name("game-upscaling-tab-optiscaler".into()),
                debug_id: "game-upscaling-tab-optiscaler".into(),
                label: t("settings.upscaling.tab.optiscaler"),
                tooltip: None,
                selected: active == 0,
                on_click: Box::new(cx.listener(|this, _, _, cx| {
                    this.upscaling_tab = 0;
                    cx.notify();
                })),
            },
            SegmentedOption {
                id: ElementId::Name("game-upscaling-tab-framegen".into()),
                debug_id: "game-upscaling-tab-framegen".into(),
                label: t("settings.upscaling.tab.frame_gen"),
                tooltip: None,
                selected: active == 1,
                on_click: Box::new(cx.listener(|this, _, window, cx| {
                    this.upscaling_tab = 1;
                    if let Some(fg) = &this.frame_gen {
                        fg.update(cx, |f, cx| f.activate(window, cx));
                    }
                    cx.notify();
                })),
            },
        ];
        let switcher = capsule_choice(tabs, false, cx);
        let top_row = if active == 1 {
            h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(switcher)
                .child(
                    frame_gen
                        .read(cx)
                        .render_method_selector(frame_gen.clone(), cx),
                )
        } else {
            h_flex().w_full().min_w_0().child(switcher)
        };
        let body: AnyElement = if active == 1 {
            frame_gen.clone().into_any_element()
        } else {
            self.form.clone().into_any_element()
        };
        v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .child(top_row)
            .child(body)
            .into_any_element()
    }

    /// Dedicated Post-processing section housing ReShade + RenoDX HDR and (on
    /// Linux) the `vkBasalt` Vulkan post-processing panel.
    pub(super) fn render_reshade(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let has_reshade = self.supports_graphics_mods(cx);
        if let Some(vkbasalt) = &self.vkbasalt
            && !has_reshade
        {
            return vkbasalt.clone().into_any_element();
        }
        let active = if self.vkbasalt.is_some() {
            self.postfx_tab
        } else {
            0
        };
        let switcher = self.vkbasalt.is_some().then(|| {
            let tabs = [
                SegmentedOption {
                    id: ElementId::Name("game-postfx-tab-reshade".into()),
                    debug_id: "game-postfx-tab-reshade".into(),
                    label: t("settings.postfx.tab.reshade"),
                    tooltip: None,
                    selected: active == 0,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.postfx_tab = 0;
                        cx.notify();
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name("game-postfx-tab-vkbasalt".into()),
                    debug_id: "game-postfx-tab-vkbasalt".into(),
                    label: t("settings.postfx.tab.vkbasalt"),
                    tooltip: None,
                    selected: active == 1,
                    on_click: Box::new(cx.listener(|this, _, window, cx| {
                        this.postfx_tab = 1;
                        if let Some(vk) = &this.vkbasalt {
                            vk.update(cx, |v, cx| v.activate(window, cx));
                        }
                        cx.notify();
                    })),
                },
            ];
            capsule_choice(tabs, false, cx)
        });
        let content: AnyElement = if let Some(vkbasalt) = &self.vkbasalt
            && active == 1
        {
            vkbasalt.clone().into_any_element()
        } else {
            let viewport_rem = f32::from(irori_ui::style::visible_size(window).width)
                / f32::from(window.rem_size());
            let two_cols = viewport_rem >= 76.0;
            let reshade_col = v_flex()
                .flex_1()
                .min_w_0()
                .w_full()
                .child(group_header(
                    t("settings.tools.group.reshade"),
                    None,
                    true,
                    cx,
                ))
                .child(self.reshade.clone());
            let renodx_col = v_flex()
                .flex_1()
                .min_w_0()
                .w_full()
                .child(group_header(
                    t("settings.tools.group.renodx"),
                    None,
                    two_cols,
                    cx,
                ))
                .child(self.renodx.clone());
            if two_cols {
                h_flex()
                    .w_full()
                    .items_start()
                    .gap_5()
                    .child(reshade_col)
                    .child(renodx_col)
                    .into_any_element()
            } else {
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(reshade_col)
                    .child(renodx_col)
                    .into_any_element()
            }
        };
        if let Some(switcher) = switcher {
            v_flex()
                .w_full()
                .gap_3()
                .child(h_flex().w_full().child(switcher))
                .child(content)
                .into_any_element()
        } else {
            content
        }
    }

    /// Wine prefix maintenance tools for non-Steam games.
    pub(super) fn render_tools(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let viewport_rem =
            f32::from(irori_ui::style::visible_size(window).width) / f32::from(window.rem_size());
        let two_cols = viewport_rem >= 76.0;
        let border = cx.theme().border;
        let enabled = self.uses_wine(cx);
        let reason = (!enabled).then(|| t("settings.tools.windows_only"));
        let tools = [
            (
                Tool::Winecfg,
                "settings.tools.winecfg.label",
                "settings.tools.winecfg.help",
                "settings.tools.winecfg.action",
            ),
            (
                Tool::Regedit,
                "settings.tools.regedit.label",
                "settings.tools.regedit.help",
                "settings.tools.regedit.action",
            ),
            (
                Tool::Winetricks,
                "settings.tools.winetricks.label",
                "settings.tools.winetricks.help",
                "settings.tools.winetricks.action",
            ),
            (
                Tool::RunExe,
                "settings.tools.run_exe.label",
                "settings.tools.run_exe.help",
                "settings.tools.run_exe.action",
            ),
            (
                Tool::KillPrefix,
                "settings.tools.kill_prefix.label",
                "settings.tools.kill_prefix.help",
                "settings.tools.kill_prefix.action",
            ),
        ];
        let open_prefix_row = {
            let row = RowState {
                label: t("settings.tools.open_prefix.label"),
                help: t("settings.tools.open_prefix.help"),
                disabled_reason: reason.clone(),
                ..Default::default()
            };
            let button = Button::new("tool-open-prefix")
                .outline()
                .small()
                .rounded(CAPSULE_RADIUS)
                .label(t("settings.tools.open_prefix.action"))
                .disabled(!enabled)
                .on_click(cx.listener(|this, _, window, cx| this.open_prefix_folder(window, cx)))
                .into_any_element();
            field_row(row, button, cx)
        };
        let prefix_card = tools
            .into_iter()
            .enumerate()
            .fold(
                group_panel(cx),
                |card, (ix, (tool, label, help, action))| {
                    let row = RowState {
                        label: t(label),
                        help: t(help),
                        disabled_reason: reason.clone(),
                        ..Default::default()
                    };
                    let button = Button::new(ElementId::Name(format!("tool-{tool:?}").into()))
                        .outline()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .label(t(action))
                        .loading(self.running.contains(&tool))
                        .disabled(!enabled || self.running.contains(&tool))
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.run_tool(tool, window, cx)),
                        )
                        .into_any_element();
                    card.child(
                        div()
                            .when(ix > 0, |d| d.border_t_1().border_color(border))
                            .child(field_row(row, button, cx)),
                    )
                },
            )
            .child(
                div()
                    .border_t_1()
                    .border_color(border)
                    .child(open_prefix_row),
            );
        let dx_card =
            DxTool::ALL
                .into_iter()
                .enumerate()
                .fold(group_panel(cx), |card, (ix, dx)| {
                    let row = RowState {
                        label: dx.label().into(),
                        help: t("settings.tools.dx.help"),
                        disabled_reason: reason.clone(),
                        ..Default::default()
                    };
                    let busy = self.running.contains(&Tool::Dx(dx, true))
                        || self.running.contains(&Tool::Dx(dx, false));
                    let buttons = h_flex()
                        .gap_2()
                        .child(
                            Button::new(ElementId::Name(format!("dx-install-{}", dx.id()).into()))
                                .outline()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .label(t("settings.common.install"))
                                .loading(self.running.contains(&Tool::Dx(dx, true)))
                                .disabled(!enabled || busy)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.run_tool(Tool::Dx(dx, true), window, cx)
                                })),
                        )
                        .child(
                            Button::new(ElementId::Name(format!("dx-remove-{}", dx.id()).into()))
                                .ghost()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .label(t("settings.common.remove"))
                                .loading(self.running.contains(&Tool::Dx(dx, false)))
                                .disabled(!enabled || busy)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.run_tool(Tool::Dx(dx, false), window, cx)
                                })),
                        )
                        .into_any_element();
                    card.child(
                        div()
                            .when(ix > 0, |d| d.border_t_1().border_color(border))
                            .child(field_row(row, buttons, cx)),
                    )
                });
        let prefix_block = v_flex()
            .w_full()
            .child(group_header(
                t("settings.tools.group.prefix"),
                None,
                true,
                cx,
            ))
            .child(prefix_card);
        let dx_block = v_flex()
            .w_full()
            .child(group_header(
                t("settings.tools.group.translation_layers"),
                None,
                two_cols,
                cx,
            ))
            .child(dx_card);
        let winetricks_block = v_flex()
            .w_full()
            .child(group_header(
                t("settings.tools.group.winetricks"),
                None,
                false,
                cx,
            ))
            .child(if enabled {
                div().pt_1().child(self.winetricks.clone())
            } else {
                group_panel(cx).child(
                    div()
                        .px_4()
                        .py_3()
                        .child(muted(t("settings.tools.windows_only"), cx)),
                )
            });
        if two_cols {
            h_flex()
                .w_full()
                .items_start()
                .gap_5()
                .child(v_flex().flex_1().min_w_0().child(prefix_block))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(dx_block)
                        .child(winetricks_block),
                )
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .child(prefix_block)
                .child(dx_block)
                .child(winetricks_block)
                .into_any_element()
        }
    }
}
