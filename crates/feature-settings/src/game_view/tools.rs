//! Prefix maintenance tools (`Tools`) and graphics shader/HDR (`ReShade`)
//! sections of `GameSettingsView`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::process::CancellationToken;
use irori_core::{InstallPlatform, OpContext};
use irori_runtime::{DxTool, Target};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;

use super::GameSettingsView;
use crate::widgets::{
    CAPSULE_RADIUS, RowState, field_row, group_header, group_panel, muted, semantic_pill_tag,
};

struct PrefixTileSpec {
    id: &'static str,
    debug_id: &'static str,
    icon: IconName,
    tone: Hsla,
    label_key: &'static str,
    help_key: &'static str,
    tool: Option<Tool>,
}

/// Prefix tools offered for Windows games managed by Irori.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Tool {
    CreatePrefix,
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
            let pick = irori_ui::file_picker::pick_game_exe(
                &self.id,
                t("settings.tools.run_exe.prompt"),
                cx,
            );
            cx.spawn_in(window, async move |this, cx| {
                if let Ok(Some(exe)) = pick.await {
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
        let created_msg = t("settings.tools.create_prefix.created");
        let ready_msg = t("settings.tools.create_prefix.ready");
        let b = backend(cx);
        let id = self.id.clone();
        let missing = t("settings.error.game_missing");
        let task = irori_ui::run(cx, async move {
            match tool {
                Tool::CreatePrefix => {
                    let prepared = b.create_game_prefix(&id, CancellationToken::new()).await?;
                    Ok(Some(if prepared.newly_initialized {
                        created_msg
                    } else {
                        ready_msg
                    }))
                }
                Tool::Winetricks => b.winetricks(&id, Vec::new()).await.map(|_| None),
                Tool::KillPrefix => irori_runtime::kill_prefix(&b.settings.game(&id))
                    .await
                    .map(|()| None),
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
                    .map(|()| done)
                }
                _ => b.run_in_prefix(&id, argv).await.map(|_| None),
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
                    Ok(Some(done)) => {
                        window.push_notification(Notification::success(done), cx);
                    }
                    Ok(None) => {}
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Unified Shaders & HDR section combining ReShade, RenoDX HDR, and (on
    /// Linux) `vkBasalt` on one adaptive Bento screen without sub-tabs.
    pub(super) fn render_reshade(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let viewport_rem =
            f32::from(irori_ui::style::visible_size(window).width) / f32::from(window.rem_size());
        let two_cols = viewport_rem >= 76.0;
        let has_reshade = self.supports_graphics_mods(cx);
        let has_vkbasalt = self.supports_vkbasalt(cx);
        let vk_settings = backend(cx).settings.game(&self.id).vkbasalt;
        let native_wide_split =
            !has_reshade && has_vkbasalt && vk_settings.enabled && viewport_rem >= 88.0;
        let max_w = if !has_reshade && !native_wide_split {
            rems(52.)
        } else {
            rems(72.)
        };

        let reshade_active =
            has_reshade && self.reshade.as_ref().is_some_and(|rs| (rs.is_active)(cx));
        let vk_active = has_vkbasalt && vk_settings.is_active();
        let conflict_banner = (reshade_active && vk_active).then(|| {
            let warning = cx.theme().warning;
            let reshade_key = self
                .reshade
                .as_ref()
                .map(|rs| (rs.overlay_key_label)(cx))
                .unwrap_or_default();
            let vk_key = if vk_settings.toggle_key.trim().is_empty() {
                "Home"
            } else {
                vk_settings.toggle_key.trim()
            };
            let key_conflict = reshade_key.eq_ignore_ascii_case(vk_key);
            let msg = if key_conflict {
                t_args("settings.postfx.conflict.hotkey", &[("key", &reshade_key)])
            } else {
                t("settings.postfx.conflict.both")
            };
            let fix_btn = (key_conflict && self.vkbasalt.is_some()).then(|| {
                Button::new("postfx-fix-hotkey-conflict")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .label(t("settings.postfx.conflict.use_end"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(vk) = &this.vkbasalt {
                            (vk.set_toggle_key)("End", window, cx);
                        }
                    }))
            });
            group_panel(cx)
                .border_color(warning.opacity(0.65))
                .px_4()
                .py_2p5()
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(semantic_pill_tag(
                                    t("settings.postfx.conflict.badge"),
                                    warning,
                                    cx,
                                ))
                                .child(div().text_xs().child(msg)),
                        )
                        .children(fix_btn),
                )
        });

        let grid: AnyElement = match (
            has_reshade,
            &self.reshade,
            &self.renodx,
            has_vkbasalt,
            &self.vkbasalt,
        ) {
            (true, Some(rs), Some(rn), true, Some(vk)) => {
                if two_cols {
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap_4()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_4()
                                .child(rs.view.clone())
                                .child(rn.view.clone()),
                        )
                        .child(div().flex_1().min_w_0().child(vk.view.clone()))
                        .into_any_element()
                } else {
                    v_flex()
                        .w_full()
                        .gap_4()
                        .child(rs.view.clone())
                        .child(rn.view.clone())
                        .child(vk.view.clone())
                        .into_any_element()
                }
            }
            (true, Some(rs), Some(rn), _, _) => {
                if two_cols {
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap_4()
                        .child(div().flex_1().min_w_0().child(rs.view.clone()))
                        .child(div().flex_1().min_w_0().child(rn.view.clone()))
                        .into_any_element()
                } else {
                    v_flex()
                        .w_full()
                        .gap_4()
                        .child(rs.view.clone())
                        .child(rn.view.clone())
                        .into_any_element()
                }
            }
            (_, _, _, true, Some(vk)) => vk.view.clone().into_any_element(),
            _ => div().into_any_element(),
        };

        v_flex()
            .w_full()
            .max_w(max_w)
            .gap_4()
            .children(conflict_banner)
            .child(grid)
            .into_any_element()
    }

    /// Wine/Proton prefix maintenance tools (`Compatibility -> Prefix Tools`).
    pub(super) fn render_tools(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let viewport_rem =
            f32::from(irori_ui::style::visible_size(window).width) / f32::from(window.rem_size());
        let two_cols = viewport_rem >= 64.0;
        let c = UiColors::of(cx);
        let hover = irori_ui::surface::hover_wash(cx);
        let tile_bg = c.bg.opacity(0.35);
        let (magenta, green, cyan) = {
            let th = cx.theme();
            (th.magenta, th.green, th.cyan)
        };
        let enabled = self.uses_wine(cx);
        let is_proton = backend(cx).settings.game(&self.id).wine_version.is_proton();
        let reason = (!enabled).then(|| t("settings.tools.windows_only"));

        let render_tile = |spec: PrefixTileSpec, cx: &mut Context<Self>| {
            let loading = spec.tool.is_some_and(|t| self.running.contains(&t));
            let disabled = !enabled || loading;
            let tip = t(spec.help_key);
            let tool = spec.tool;
            let icon_el = if loading {
                Icon::new(IconName::LoaderCircle)
                    .small()
                    .text_color(c.muted)
                    .into_any_element()
            } else {
                icon_halo(spec.icon, spec.tone, rems(1.9), cx).into_any_element()
            };
            v_flex()
                .id(ElementId::Name(spec.id.into()))
                .debug_selector(move || spec.debug_id.to_string())
                .flex_1()
                .min_w_0()
                .gap_2()
                .p_3()
                .rounded_lg()
                .border_1()
                .border_color(c.hairline)
                .bg(tile_bg)
                .when(!disabled, |el| {
                    el.cursor_pointer()
                        .keyboard_focusable(cx)
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(move |this, _, window, cx| match tool {
                            Some(t) => this.run_tool(t, window, cx),
                            None => this.open_prefix_folder(window, cx),
                        }))
                })
                .when(disabled, |el| el.opacity(0.5))
                .tooltip(move |window, cx| irori_ui::tooltip::plain(tip.clone(), window, cx))
                .child(icon_el)
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(c.fg)
                        .truncate()
                        .child(t(spec.label_key)),
                )
        };

        let [tile_winecfg, tile_regedit, tile_run_exe, tile_folder] = [
            PrefixTileSpec {
                id: "prefix-tile-winecfg",
                debug_id: "tool-Winecfg",
                icon: IconName::SlidersHorizontal,
                tone: c.primary,
                label_key: "settings.tools.winecfg.label",
                help_key: "settings.tools.winecfg.help",
                tool: Some(Tool::Winecfg),
            },
            PrefixTileSpec {
                id: "prefix-tile-regedit",
                debug_id: "tool-Regedit",
                icon: IconName::FileBraces,
                tone: magenta,
                label_key: "settings.tools.regedit.label",
                help_key: "settings.tools.regedit.help",
                tool: Some(Tool::Regedit),
            },
            PrefixTileSpec {
                id: "prefix-tile-run-exe",
                debug_id: "tool-RunExe",
                icon: IconName::Play,
                tone: green,
                label_key: "settings.tools.run_exe.label",
                help_key: "settings.tools.run_exe.help",
                tool: Some(Tool::RunExe),
            },
            PrefixTileSpec {
                id: "prefix-tile-folder",
                debug_id: "tool-open-prefix",
                icon: IconName::FolderOpen,
                tone: cyan,
                label_key: "settings.tools.open_prefix.label",
                help_key: "settings.tools.open_prefix.help",
                tool: None,
            },
        ]
        .map(|spec| render_tile(spec, cx));

        let lifecycle_btn = |id: &'static str,
                             icon,
                             label_key,
                             help_key,
                             tool,
                             outline: bool,
                             cx: &mut Context<Self>| {
            let busy = self.running.contains(&tool);
            let btn = Button::new(id)
                .debug_selector(move || id.to_string())
                .flex_1()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(icon)
                .label(t(label_key))
                .tooltip(t(help_key))
                .loading(busy)
                .disabled(!enabled || busy)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.run_tool(tool, window, cx);
                }));
            if outline { btn.outline() } else { btn.ghost() }
        };

        let lifecycle_footer = h_flex()
            .w_full()
            .px_3()
            .py_2p5()
            .gap_2()
            .border_t_1()
            .border_color(c.hairline)
            .child(lifecycle_btn(
                "tool-CreatePrefix",
                IconName::FolderPlus,
                "settings.tools.create_prefix.action",
                "settings.tools.create_prefix.help",
                Tool::CreatePrefix,
                true,
                cx,
            ))
            .child(lifecycle_btn(
                "tool-KillPrefix",
                IconName::CircleStop,
                "settings.tools.kill_prefix.action",
                "settings.tools.kill_prefix.help",
                Tool::KillPrefix,
                false,
                cx,
            ));

        let prefix_card = group_panel(cx)
            .when_some(reason.clone(), |card, note| {
                card.child(
                    div()
                        .px_4()
                        .py_2p5()
                        .border_b_1()
                        .border_color(c.hairline)
                        .child(muted(note, cx).text_xs()),
                )
            })
            .child(
                v_flex()
                    .w_full()
                    .p_3()
                    .gap_2()
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .child(tile_winecfg)
                            .child(tile_regedit),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .child(tile_run_exe)
                            .child(tile_folder),
                    ),
            )
            .child(lifecycle_footer);

        let prefix_block = v_flex()
            .w_full()
            .child(group_header(
                t("settings.tools.group.prefix"),
                None,
                true,
                cx,
            ))
            .child(prefix_card);

        let dx_block = (!is_proton).then(|| {
            let dx_card =
                DxTool::ALL
                    .into_iter()
                    .enumerate()
                    .fold(group_panel(cx), |card, (ix, dx)| {
                        let row = RowState {
                            label: dx.label().into(),
                            disabled_reason: reason.clone(),
                            ..Default::default()
                        };
                        let busy = self.running.contains(&Tool::Dx(dx, true))
                            || self.running.contains(&Tool::Dx(dx, false));
                        let dx_btn = |install: bool, cx: &mut Context<Self>| {
                            let (prefix, key) = if install {
                                ("dx-install-", "settings.common.install")
                            } else {
                                ("dx-remove-", "settings.common.remove")
                            };
                            let btn =
                                Button::new(ElementId::Name(format!("{prefix}{}", dx.id()).into()))
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .label(t(key))
                                    .loading(self.running.contains(&Tool::Dx(dx, install)))
                                    .disabled(!enabled || busy)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.run_tool(Tool::Dx(dx, install), window, cx)
                                    }));
                            if install { btn.outline() } else { btn.ghost() }
                        };
                        let buttons = h_flex()
                            .gap_1p5()
                            .child(dx_btn(true, cx))
                            .child(dx_btn(false, cx))
                            .into_any_element();
                        card.child(
                            div()
                                .when(ix > 0, |d| d.border_t_1().border_color(c.hairline))
                                .child(field_row(row, buttons, cx)),
                        )
                    });
            v_flex()
                .w_full()
                .child(group_header(
                    t("settings.tools.group.translation_layers"),
                    None,
                    false,
                    cx,
                ))
                .child(dx_card)
        });

        let winetricks_gui_btn = Button::new("tool-Winetricks")
            .debug_selector(|| "tool-Winetricks".into())
            .ghost()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Package)
            .label(t("settings.tools.winetricks.action"))
            .tooltip(t("settings.tools.winetricks.help"))
            .loading(self.running.contains(&Tool::Winetricks))
            .disabled(!enabled || self.running.contains(&Tool::Winetricks))
            .on_click(cx.listener(|this, _, window, cx| {
                this.run_tool(Tool::Winetricks, window, cx);
            }));

        let winetricks_block = v_flex()
            .w_full()
            .min_w_0()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt(if two_cols { rems(0.25) } else { rems(1.25) })
                    .pb_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(c.muted)
                            .child(t("settings.tools.group.winetricks").to_uppercase()),
                    )
                    .child(winetricks_gui_btn),
            )
            .child(if enabled {
                self.winetricks.clone().into_any_element()
            } else {
                group_panel(cx)
                    .child(
                        div()
                            .px_4()
                            .py_3()
                            .child(muted(t("settings.tools.windows_only"), cx)),
                    )
                    .into_any_element()
            });

        if two_cols {
            h_flex()
                .w_full()
                .max_w(rems(84.))
                .items_start()
                .gap_5()
                .child(
                    v_flex()
                        .w(rems(25.))
                        .flex_shrink_0()
                        .child(prefix_block)
                        .children(dx_block),
                )
                .child(v_flex().flex_1().min_w_0().child(winetricks_block))
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .max_w(rems(60.))
                .child(prefix_block)
                .children(dx_block)
                .child(winetricks_block)
                .into_any_element()
        }
    }
}
