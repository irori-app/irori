//! Rendering for [`ModToolsModal`]: tool rows, add-tool form, and launch confirmation.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled as _, Window, div, px,
};
use irori_services_mods::{ModTool, ModToolPreset};

use irori_ui::backend;
use irori_ui::components::{CAPSULE_RADIUS, ModalShell, Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::max_h_scroll;
use irori_ui::surface::{surface, surface_box, surface_inset};
use irori_ui::theme::UiColors;

use super::{ModToolsModal, render_tool_output_banner};

impl ModToolsModal {
    fn render_tool_row(&self, tool: &ModTool, locked: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let status = self.prefix_status.get(&tool.id);
        let checking = self.checking_tool_id.as_deref() == Some(tool.id.as_str());
        let installing = self.installing_tool_id.as_deref() == Some(tool.id.as_str());

        let status_pill: Option<AnyElement> = status.map(|st| {
            if st.is_ready() {
                Pill::tonal(t("ui.mod_tools.prefix_ready"), PillTone::Success).into_any_element()
            } else if st.protontricks_missing {
                Pill::tonal(t("ui.mod_tools.protontricks_missing"), PillTone::Warning)
                    .into_any_element()
            } else if !st.prefix_exists {
                Pill::tonal(t("ui.mod_tools.prefix_missing"), PillTone::Warning).into_any_element()
            } else {
                let joined = st.missing_verbs.join(", ");
                Pill::tonal(
                    t_args("ui.mod_tools.missing_verbs", &[("verbs", joined.as_str())]),
                    PillTone::Warning,
                )
                .into_any_element()
            }
        });

        let fix_btn = status.and_then(|st| {
            if !st.prefix_exists || st.missing_verbs.is_empty() || st.protontricks_missing {
                return None;
            }
            let tid = tool.id.clone();
            let verbs = st.missing_verbs.clone();
            Some(
                Button::new(ElementId::Name(format!("mt-fix-{}", tool.id).into()))
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Download)
                    .loading(installing)
                    .disabled(locked || installing)
                    .label(t("ui.mod_tools.install_runtimes"))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.install_runtimes(tid.clone(), verbs.clone(), w, cx);
                    })),
            )
        });

        let check_btn = (!cfg!(windows)).then(|| {
            let tid = tool.id.clone();
            Button::new(ElementId::Name(format!("mt-chk-{}", tool.id).into()))
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::ShieldCheck)
                .loading(checking)
                .disabled(checking || installing)
                .label(t("ui.mod_tools.check_prefix"))
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.check_prefix(tid.clone(), w, cx);
                }))
        });

        let tool_for_run = tool.clone();
        let tid_rm = tool.id.clone();
        surface(cx)
            .p_3()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .flex_wrap()
                                    .child(div().text_sm().font_medium().child(tool.name.clone()))
                                    .child(Pill::neutral(tool.preset.default_name().into()))
                                    .children(status_pill),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c.muted)
                                    .truncate()
                                    .child(tool.executable.clone()),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1p5()
                            .children(fix_btn)
                            .children(check_btn)
                            .child(
                                Button::new(ElementId::Name(format!("mt-run-{}", tool.id).into()))
                                    .primary()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Play)
                                    .disabled(locked || installing)
                                    .label(t("ui.mod_tools.run"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.confirm_run = Some(tool_for_run.clone());
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("mt-rm-{}", tool.id).into()))
                                    .ghost()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Trash)
                                    .disabled(locked)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.remove_tool(tid_rm.clone(), w, cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_add_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let presets =
            h_flex()
                .flex_wrap()
                .gap_1p5()
                .children(ModToolPreset::ALL.iter().copied().map(|preset| {
                    let active = self.preset == preset;
                    let mut btn = Button::new(ElementId::Name(
                        format!("mt-preset-{}", preset.default_name()).into(),
                    ))
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .label(preset.default_name())
                    .on_click(cx.listener(move |this, _, w, cx| this.select_preset(preset, w, cx)));
                    if active {
                        btn = btn.primary();
                    } else {
                        btn = btn.outline();
                    }
                    btn
                }));

        surface_box(cx)
            .p_3()
            .gap_2p5()
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted)
                    .child(t("ui.mod_tools.preset_label")),
            )
            .child(presets)
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .child(t("ui.mod_tools.name_label")),
                    )
                    .child(Input::new(&self.name_input).small()),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .child(t("ui.mod_tools.exe_label")),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Input::new(&self.exe_input).small()),
                            )
                            .child(
                                Button::new("mt-browse-exe")
                                    .outline()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::FolderOpen)
                                    .label(t("ui.mod_tools.browse"))
                                    .on_click(cx.listener(|this, _, w, cx| this.browse_exe(w, cx))),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .child(t("ui.mod_tools.args_label")),
                    )
                    .child(Input::new(&self.args_input).small()),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_1p5()
                    .child(
                        Button::new("mt-add-cancel")
                            .ghost()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("ui.mod_tools.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.adding = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("mt-add-save")
                            .primary()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Check)
                            .label(t("ui.mod_tools.save"))
                            .on_click(cx.listener(|this, _, w, cx| this.save_new_tool(w, cx))),
                    ),
            )
            .into_any_element()
    }
}

impl Render for ModToolsModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let running = backend(cx).is_running(&self.game_id);

        if let Some(tool) = self.confirm_run.clone() {
            let enabled_count = self
                .view
                .as_ref()
                .map_or(0, |v| v.list.mods.iter().filter(|m| m.enabled).count());
            let body = v_flex()
                .id("mod-tools-confirm-root")
                .debug_selector(|| "mod-tools-confirm-root".into())
                .gap_3()
                .child(div().text_sm().font_semibold().child(t_args(
                    "ui.mod_tools.confirm_title",
                    &[("tool", tool.name.as_str())],
                )))
                .child(
                    surface_inset(cx)
                        .p_3()
                        .text_sm()
                        .text_color(c.muted)
                        .child(t_args(
                            "ui.mod_tools.confirm_body",
                            &[
                                ("tool", tool.name.as_str()),
                                ("game", self.game_title.as_str()),
                                ("count", &enabled_count.to_string()),
                            ],
                        )),
                )
                .into_any_element();
            let cancel_btn = Button::new("mt-confirm-cancel")
                .ghost()
                .small()
                .rounded(CAPSULE_RADIUS)
                .label(t("ui.mod_tools.cancel"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.confirm_run = None;
                    cx.notify();
                }))
                .into_any_element();
            let launch_btn = Button::new("mt-confirm-launch")
                .primary()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Play)
                .disabled(running)
                .label(t("ui.mod_tools.confirm_launch"))
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.launch_confirmed(tool.clone(), w, cx);
                }))
                .into_any_element();
            return ModalShell::new(body).footer_actions(vec![cancel_btn, launch_btn]);
        }

        let tools: Vec<ModTool> = self
            .view
            .as_ref()
            .map(|v| v.list.tools.clone())
            .unwrap_or_default();
        let written_files = self.view.as_ref().map_or(0, |v| v.written_files);
        let entity = cx.entity().downgrade();
        let output_banner = self
            .last_finished
            .clone()
            .or_else(|| (written_files > 0).then(|| ("Mod Tool".to_string(), written_files)))
            .map(|(tool_name, delta)| {
                render_tool_output_banner(
                    "mt-output",
                    self.game_id.clone(),
                    tool_name,
                    delta,
                    move |_, cx| {
                        let _ok = entity.update(cx, |this, cx| {
                            this.last_finished = None;
                            cx.notify();
                        });
                    },
                    cx,
                )
            });

        let list_el: AnyElement = if self.loading {
            div()
                .text_sm()
                .text_color(c.muted)
                .py_4()
                .child(t("ui.mod_tools.loading"))
                .into_any_element()
        } else if tools.is_empty() && !self.adding {
            surface_inset(cx)
                .p_4()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_medium()
                        .child(t("ui.mod_tools.empty_title")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(c.muted)
                        .child(t("ui.mod_tools.empty_body")),
                )
                .into_any_element()
        } else {
            v_flex()
                .gap_2()
                .children(
                    tools
                        .iter()
                        .map(|tool| self.render_tool_row(tool, running, cx)),
                )
                .into_any_element()
        };

        let body = max_h_scroll(
            "mod-tools-modal-scroll",
            px(460.),
            v_flex()
                .gap_3()
                .child(
                    div()
                        .text_xs()
                        .text_color(c.muted)
                        .child(t("ui.mod_tools.subtitle")),
                )
                .children(output_banner)
                .child(list_el)
                .when(self.adding, |col| col.child(self.render_add_form(cx))),
        )
        .id("mod-tools-modal-root")
        .debug_selector(|| "mod-tools-modal-root".into())
        .into_any_element();

        let add_btn = (!self.adding).then(|| {
            Button::new("mt-open-add")
                .outline()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Plus)
                .disabled(running)
                .label(t("ui.mod_tools.add_tool"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.adding = true;
                    cx.notify();
                }))
                .into_any_element()
        });
        let close_btn = Button::new("mt-close")
            .ghost()
            .small()
            .rounded(CAPSULE_RADIUS)
            .label(t("ui.mod_tools.close"))
            .on_click(|_, w, cx| w.close_dialog(cx))
            .into_any_element();
        let mut footer = Vec::new();
        if let Some(add) = add_btn {
            footer.push(add);
        }
        footer.push(close_btn);
        ModalShell::new(body).footer_actions(footer)
    }
}
