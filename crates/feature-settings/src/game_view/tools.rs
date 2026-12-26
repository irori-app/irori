//! Prefix maintenance tools (`Tools`) and graphics shader/HDR (`ReShade`)
//! sections of `GameSettingsView`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement, ParentElement as _, SharedString, Styled as _,
    Window, div, rems,
};
use irori_core::process::CancellationToken;
use irori_core::{InstallPlatform, OpContext};
use irori_runtime::{DxTool, Target};
use irori_services::games::PrefixComponents as _;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use super::GameSettingsView;
use crate::widgets::{
    CAPSULE_RADIUS, RowState, field_row, group_header, group_panel, semantic_pill_tag,
};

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
        if tool == Tool::KillPrefix {
            let view = cx.entity().downgrade();
            crate::widgets::open_confirm_dialog(
                crate::widgets::ConfirmDialogSpec {
                    id_prefix: "stop-prefix",
                    icon: IconName::CircleStop,
                    title: format!(
                        "{} · {}",
                        t("settings.tools.kill_prefix.action"),
                        self.title(cx)
                    )
                    .into(),
                    description: t("settings.tools.kill_prefix.help"),
                    confirm_label: t("settings.tools.kill_prefix.action"),
                    danger: true,
                },
                move |window, cx| {
                    view.update(cx, |this, cx| {
                        this.start_tool(Tool::KillPrefix, Vec::new(), window, cx)
                    })
                    .ok();
                },
                window,
                cx,
            );
            return;
        }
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

    pub(super) fn open_prefix_folder(&self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::state::run_infallible(cx, async move {
            irori_core::task::spawn_blocking(move || {
                let prefix = b.component_prefix(&id).ok()?;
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
            if id.runner == irori_core::Runner::Steam {
                if tool == Tool::RunExe {
                    b.run_proton_program(&id, std::path::Path::new(&argv[0]))
                        .await?;
                } else {
                    anyhow::ensure!(
                        matches!(tool, Tool::Winecfg | Tool::Regedit | Tool::Winetricks),
                        "Unsupported Steam tool"
                    );
                    b.protontricks(&id, argv).await?;
                }
                return Ok(None);
            }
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

    /// Keep the conflict visible regardless of the selected shader editor.
    pub(super) fn render_reshade(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let has_reshade = self.supports_graphics_mods(cx);
        let has_vkbasalt = self.supports_vkbasalt(cx);
        let vk_settings = backend(cx).settings.game(&self.id).vkbasalt;
        let reshade_active =
            has_reshade && self.reshade.as_ref().is_some_and(|rs| (rs.is_active)(cx));
        let vk_active = has_vkbasalt && self.vkbasalt.as_ref().is_some_and(|vk| (vk.is_active)(cx));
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
            let effects = self
                .reshade
                .as_ref()
                .map(|rs| (rs.effects_key_label)(cx))
                .unwrap_or_default();
            let suggested = alternative_hotkey(vk_key, [&reshade_key, &effects]);
            let key_conflict = suggested.is_some();
            let msg = if key_conflict {
                t_args("settings.postfx.conflict.hotkey", &[("key", vk_key)])
            } else {
                t("settings.postfx.conflict.both")
            };
            let fix_btn = suggested.filter(|_| self.vkbasalt.is_some()).map(|next| {
                Button::new("postfx-fix-hotkey-conflict")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .label(t_args(
                        "settings.optiscaler.switch_channel",
                        &[("channel", next)],
                    ))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(vk) = &this.vkbasalt {
                            (vk.set_toggle_key)(next, window, cx);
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
                        .children(fix_btn)
                        .child(
                            Button::new("postfx-stop-vk")
                                .outline()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .label(t_args(
                                    "settings.framegen.turn_off_engine",
                                    &[("engine", "vkBasalt")],
                                ))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let b = backend(cx);
                                    let mut settings = b.settings.game(&this.id).vkbasalt;
                                    settings.enabled = false;
                                    b.settings.set_game_value(
                                        &this.id,
                                        "iroriVkBasalt",
                                        serde_json::to_value(settings).ok(),
                                    );
                                    cx.notify();
                                })),
                        ),
                )
        });

        v_flex()
            .w_full()
            .max_w(rems(72.))
            .gap_4()
            .children(conflict_banner)
            .child(self.shader_picker(window, cx))
            .into_any_element()
    }

    pub(super) fn dx_tools(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = UiColors::of(cx);
        let enabled = self.uses_wine(cx);
        let is_proton = backend(cx).settings.game(&self.id).wine_version.is_proton();
        let reason = (!enabled).then(|| t("settings.tools.windows_only"));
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

        dx_block.map(IntoElement::into_any_element)
    }
}

fn alternative_hotkey(current: &str, used: [&str; 2]) -> Option<&'static str> {
    let taken = |k: &str| used.iter().any(|v| v.trim().eq_ignore_ascii_case(k.trim()));
    if current.trim().is_empty() || !taken(current) {
        return None;
    }
    ["End", "Scroll_Lock", "F10", "F11", "F9"]
        .into_iter()
        .find(|k| !taken(k))
}

#[test]
fn alternative_hotkey_avoids_both_reshade_bindings() {
    assert_eq!(
        alternative_hotkey("Home", ["home", "End"]),
        Some("Scroll_Lock")
    );
    assert_eq!(alternative_hotkey("Home", ["Insert", "End"]), None);
}
