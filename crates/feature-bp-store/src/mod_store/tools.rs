//! Gamepad-first Mod Tools sheet for Big Picture: tool list, prefix health
//! badges, 1-click runtime install, explicit confirmation before launching
//! with mods deployed, and 1-click `.written/` output promotion.

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_services_mods::{ModTool, ModToolPrefixStatus};
use irori_ui::i18n::{t, t_args};

use super::ModStoreState;
use super::types::{ModOverlaySheet, is_ultrawide};
use crate::BpStoreView;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::nav_sound::Cue;
use irori_ui_bigpicture::row_helpers::{
    bp_centered_overlay, bp_dialog_btn, bp_h_box, bp_muted, bp_muted_xs, bp_tag, bp_title, bp_v_box,
};
use irori_ui_bigpicture::tab_rail::bp_modal_surface;

#[derive(Debug, Clone)]
enum ToolSheetRow {
    PromoteOutput { tool_name: String, count: usize },
    Tool(ModTool),
}

impl ModStoreState {
    fn tool_sheet_rows(&self) -> Vec<ToolSheetRow> {
        let mut rows = Vec::new();
        let written = self.mods_view.as_ref().map_or(0, |v| v.written_files);
        if let Some((ref name, delta)) = self.tool_output {
            rows.push(ToolSheetRow::PromoteOutput {
                tool_name: name.clone(),
                count: delta.max(written),
            });
        } else if written > 0 {
            rows.push(ToolSheetRow::PromoteOutput {
                tool_name: "Mod Tool".to_string(),
                count: written,
            });
        }
        if let Some(view) = &self.mods_view {
            for tool in &view.list.tools {
                rows.push(ToolSheetRow::Tool(tool.clone()));
            }
        }
        rows
    }
}

impl BpStoreView {
    pub(super) fn tools_sheet_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((cur, confirm_id, confirm_ix, rows)) =
            self.mod_store.as_ref().and_then(|ms| match &ms.sheet {
                Some(ModOverlaySheet::Tools {
                    ix,
                    confirm_tool_id,
                    confirm_ix,
                }) => Some((
                    *ix,
                    confirm_tool_id.clone(),
                    *confirm_ix,
                    ms.tool_sheet_rows(),
                )),
                _ => None,
            })
        else {
            return false;
        };

        if let Some(tid) = confirm_id {
            match input {
                GamepadInput::Left
                | GamepadInput::Up
                | GamepadInput::Right
                | GamepadInput::Down => {
                    let target =
                        usize::from(matches!(input, GamepadInput::Right | GamepadInput::Down));
                    self.with_mod_store(|ms| {
                        ms.sheet = Some(ModOverlaySheet::Tools {
                            ix: cur,
                            confirm_tool_id: Some(tid),
                            confirm_ix: target,
                        });
                    });
                    self.emit_cue(
                        if confirm_ix == target {
                            Cue::Bump
                        } else {
                            Cue::Move
                        },
                        cx,
                    );
                }
                GamepadInput::Confirm if confirm_ix == 1 => {
                    self.emit_cue(Cue::Confirm, cx);
                    self.with_mod_store(|ms| {
                        ms.sheet = Some(ModOverlaySheet::Tools {
                            ix: cur,
                            confirm_tool_id: None,
                            confirm_ix: 0,
                        });
                    });
                    self.bp_run_mod_tool(tid, window, cx);
                }
                GamepadInput::Confirm | GamepadInput::Back | GamepadInput::Menu => {
                    self.with_mod_store(|ms| {
                        ms.sheet = Some(ModOverlaySheet::Tools {
                            ix: cur,
                            confirm_tool_id: None,
                            confirm_ix: 0,
                        });
                    });
                    self.emit_cue(Cue::Back, cx);
                }
                _ => {}
            }
            cx.notify();
            return true;
        }

        let last = rows.len().saturating_sub(1);
        match input {
            GamepadInput::Up => {
                let next = cur.saturating_sub(1);
                self.with_mod_store(|ms| {
                    ms.sheet = Some(ModOverlaySheet::Tools {
                        ix: next,
                        confirm_tool_id: None,
                        confirm_ix: 0,
                    });
                });
                self.emit_cue(if next == cur { Cue::Bump } else { Cue::Move }, cx);
            }
            GamepadInput::Down => {
                let next = (cur + 1).min(last);
                self.with_mod_store(|ms| {
                    ms.sheet = Some(ModOverlaySheet::Tools {
                        ix: next,
                        confirm_tool_id: None,
                        confirm_ix: 0,
                    });
                });
                self.emit_cue(if next == cur { Cue::Bump } else { Cue::Move }, cx);
            }
            GamepadInput::Confirm => match rows.get(cur) {
                Some(ToolSheetRow::PromoteOutput { tool_name, .. }) => {
                    self.emit_cue(Cue::Confirm, cx);
                    self.bp_promote_tool_output(tool_name.clone(), window, cx);
                }
                Some(ToolSheetRow::Tool(tool)) => {
                    self.emit_cue(Cue::MenuOpen, cx);
                    let tid = tool.id.clone();
                    self.with_mod_store(|ms| {
                        ms.sheet = Some(ModOverlaySheet::Tools {
                            ix: cur,
                            confirm_tool_id: Some(tid),
                            confirm_ix: 0,
                        });
                    });
                }
                None => {}
            },
            GamepadInput::Alt => {
                if let Some(ToolSheetRow::Tool(tool)) = rows.get(cur) {
                    let existing = self
                        .mod_store
                        .as_ref()
                        .and_then(|ms| ms.tool_prefix_status.get(&tool.id).cloned());
                    match existing {
                        Some(st)
                            if st.prefix_exists
                                && !st.missing_verbs.is_empty()
                                && !st.protontricks_missing =>
                        {
                            self.emit_cue(Cue::Confirm, cx);
                            self.bp_install_tool_runtimes(
                                tool.id.clone(),
                                st.missing_verbs,
                                window,
                                cx,
                            );
                        }
                        _ => {
                            self.emit_cue(Cue::Toggle, cx);
                            self.bp_check_tool_prefix(tool.id.clone(), window, cx);
                        }
                    }
                }
            }
            GamepadInput::Back | GamepadInput::Menu => {
                self.with_mod_store(|ms| ms.sheet = None);
                self.emit_cue(Cue::Back, cx);
            }
            _ => {}
        }
        cx.notify();
        true
    }

    pub(super) fn render_tools_sheet(
        &self,
        ms: &ModStoreState,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(ModOverlaySheet::Tools {
            ix: cur,
            confirm_tool_id,
            confirm_ix,
        }) = ms.sheet.as_ref()
        else {
            return div().into_any_element();
        };
        let (cur, confirm_tool_id, confirm_ix) = (*cur, confirm_tool_id.as_deref(), *confirm_ix);
        let rows = ms.tool_sheet_rows();
        let cur = cur.min(rows.len().saturating_sub(1));
        let wide = is_ultrawide(m);
        let sheet_w = if wide {
            66.0_f32.min((m.width - 4.0).max(36.0))
        } else {
            38.0_f32.min((m.width - 3.0).max(24.0))
        };

        if let Some(tid) = confirm_tool_id
            && let Some(tool) = ms
                .mods_view
                .as_ref()
                .and_then(|v| v.list.tools.iter().find(|t| t.id == tid))
        {
            let enabled_count = ms
                .mods_view
                .as_ref()
                .map_or(0, |v| v.list.mods.iter().filter(|m| m.enabled).count());
            let game_title = ms
                .current_game()
                .map(|g| g.title.clone())
                .unwrap_or_default();
            let tid_ok = tool.id.clone();
            let confirm = bp_v_box(
                1.05,
                bp_modal_surface(c, 0.97, 0.98, cx),
                c.foreground.opacity(0.14),
            )
            .id("bp-mod-tool-confirm")
            .debug_selector(|| "bp-mod-tool-confirm".into())
            .role(Role::AlertDialog)
            .w(rems(34.0_f32.min((m.width - 3.0).max(24.0))))
            .p_6()
            .gap_4()
            .shadow_2xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                bp_title(
                    t_args(
                        "ui.mod_tools.confirm_title",
                        &[("tool", tool.name.as_str())],
                    ),
                    c,
                )
                .font_bold(),
            )
            .child(bp_muted(
                t_args(
                    "ui.mod_tools.confirm_body",
                    &[
                        ("tool", tool.name.as_str()),
                        ("game", game_title.as_str()),
                        ("count", &enabled_count.to_string()),
                    ],
                ),
                c,
            ))
            .child(
                h_flex()
                    .w_full()
                    .gap_2p5()
                    .child(bp_dialog_btn(
                        "bp-tool-confirm-cancel",
                        t("bigpicture.overlay.cancel"),
                        confirm_ix == 0,
                        false,
                        c,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.with_mod_store(|ms| {
                                ms.sheet = Some(ModOverlaySheet::Tools {
                                    ix: cur,
                                    confirm_tool_id: None,
                                    confirm_ix: 0,
                                });
                            });
                            this.emit_cue(Cue::Back, cx);
                            this.refocus(window, cx);
                            cx.notify();
                        })),
                    ))
                    .child(bp_dialog_btn(
                        "bp-tool-confirm-launch",
                        t("ui.mod_tools.confirm_launch"),
                        confirm_ix == 1,
                        false,
                        c,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.emit_cue(Cue::Confirm, cx);
                            this.with_mod_store(|ms| {
                                ms.sheet = Some(ModOverlaySheet::Tools {
                                    ix: cur,
                                    confirm_tool_id: None,
                                    confirm_ix: 0,
                                });
                            });
                            this.bp_run_mod_tool(tid_ok.clone(), window, cx);
                            this.refocus(window, cx);
                        })),
                    )),
            );

            return div()
                .absolute()
                .inset_0()
                .bg(c.background.opacity(0.62))
                .child(bp_centered_overlay(
                    "bp-mod-tool-confirm-in",
                    confirm.into_any_element(),
                ))
                .into_any_element();
        }

        let list_el: AnyElement = if rows.is_empty() {
            bp_v_box(0.75, c.foreground.opacity(0.05), c.foreground.opacity(0.10))
                .w_full()
                .p_5()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(c.foreground)
                        .child(t("ui.mod_tools.empty_title")),
                )
                .child(bp_muted(t("bigpicture.mods.tools.empty_desktop_hint"), c))
                .into_any_element()
        } else {
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .children(
                    rows.iter()
                        .enumerate()
                        .map(|(ix, row)| self.render_tool_sheet_row(ix, row, ix == cur, ms, c, cx)),
                )
                .into_any_element()
        };

        let body: AnyElement = if wide && !rows.is_empty() {
            let side = render_tool_side_panel(rows.get(cur), ms, c);
            h_flex()
                .w_full()
                .gap_4()
                .items_start()
                .child(list_el)
                .child(side)
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_3()
                .child(list_el)
                .child(bp_muted_xs(t("bigpicture.mods.tools.controls_hint"), c))
                .into_any_element()
        };

        let sheet = bp_v_box(
            1.05,
            bp_modal_surface(c, 0.97, 0.98, cx),
            c.foreground.opacity(0.14),
        )
        .id("bp-mod-tools-sheet")
        .debug_selector(|| "bp-mod-tools-sheet".into())
        .role(Role::Dialog)
        .w(rems(sheet_w))
        .p_6()
        .gap_4()
        .shadow_2xl()
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(bp_title(t("ui.mod_tools.title"), c).font_bold())
        .child(body);

        div()
            .absolute()
            .inset_0()
            .bg(c.background.opacity(0.62))
            .child(bp_centered_overlay(
                "bp-mod-tools-in",
                sheet.into_any_element(),
            ))
            .into_any_element()
    }

    fn render_tool_sheet_row(
        &self,
        ix: usize,
        row: &ToolSheetRow,
        focused: bool,
        ms: &ModStoreState,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (bg, bd, fg) = if focused {
            (c.primary, c.primary, c.primary_foreground)
        } else {
            (
                c.foreground.opacity(0.06),
                c.foreground.opacity(0.11),
                c.foreground,
            )
        };
        match row {
            ToolSheetRow::PromoteOutput { tool_name, count } => {
                let name = format!("{} Output", tool_name.trim());
                let tname = tool_name.clone();
                bp_h_box(0.65, bg, bd)
                    .id("bp-tool-promote-row")
                    .debug_selector(|| "bp-tool-promote-row".into())
                    .role(Role::Button)
                    .w_full()
                    .px_3p5()
                    .py_2p5()
                    .justify_between()
                    .gap_2()
                    .cursor_pointer()
                    .text_sm()
                    .font_semibold()
                    .text_color(fg)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(Icon::new(IconName::Package).small())
                            .child(div().min_w_0().truncate().child(t_args(
                                "ui.mod_tools.promote_cta",
                                &[("name", name.as_str())],
                            ))),
                    )
                    .child(bp_tag(
                        SharedString::from(count.to_string()),
                        if focused {
                            c.primary_foreground.opacity(0.22)
                        } else {
                            c.primary.opacity(0.22)
                        },
                        fg,
                    ))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.emit_cue(Cue::Confirm, cx);
                        this.bp_promote_tool_output(tname.clone(), window, cx);
                        this.refocus(window, cx);
                    }))
                    .into_any_element()
            }
            ToolSheetRow::Tool(tool) => {
                let status = ms.tool_prefix_status.get(&tool.id);
                let checking = ms.checking_tool_id.as_deref() == Some(tool.id.as_str());
                let badge = status.map(prefix_badge_label);
                let tid = tool.id.clone();
                bp_h_box(0.65, bg, bd)
                    .id(SharedString::from(format!("bp-tool-row-{ix}")))
                    .role(Role::Button)
                    .w_full()
                    .px_3p5()
                    .py_2p5()
                    .justify_between()
                    .gap_2()
                    .cursor_pointer()
                    .text_sm()
                    .font_semibold()
                    .text_color(fg)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(div().min_w_0().truncate().child(tool.name.clone()))
                                    .child(bp_tag(
                                        SharedString::new_static(tool.preset.default_name()),
                                        if focused {
                                            c.primary_foreground.opacity(0.20)
                                        } else {
                                            c.foreground.opacity(0.10)
                                        },
                                        fg,
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .truncate()
                                    .text_color(if focused {
                                        c.primary_foreground.opacity(0.85)
                                    } else {
                                        c.muted_foreground
                                    })
                                    .child(tool.executable.clone()),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1p5()
                            .when(checking, |d| d.child(Spinner::new()))
                            .when_some(badge, |d, b| {
                                d.child(bp_tag(
                                    b,
                                    if focused {
                                        c.primary_foreground.opacity(0.20)
                                    } else {
                                        c.foreground.opacity(0.10)
                                    },
                                    fg,
                                ))
                            }),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.with_mod_store(|ms| {
                            ms.sheet = Some(ModOverlaySheet::Tools {
                                ix,
                                confirm_tool_id: Some(tid.clone()),
                                confirm_ix: 0,
                            });
                        });
                        this.emit_cue(Cue::MenuOpen, cx);
                        this.refocus(window, cx);
                        cx.notify();
                    }))
                    .into_any_element()
            }
        }
    }
}

fn prefix_badge_label(st: &ModToolPrefixStatus) -> SharedString {
    if st.is_ready() {
        t("ui.mod_tools.prefix_ready")
    } else if st.protontricks_missing {
        t("ui.mod_tools.protontricks_missing")
    } else if !st.prefix_exists {
        t("ui.mod_tools.prefix_missing")
    } else {
        let joined = st.missing_verbs.join(", ");
        t_args("ui.mod_tools.missing_verbs", &[("verbs", joined.as_str())])
    }
}

fn render_tool_side_panel(row: Option<&ToolSheetRow>, ms: &ModStoreState, c: Colors) -> AnyElement {
    let mut box_el = bp_v_box(0.75, c.foreground.opacity(0.05), c.foreground.opacity(0.10))
        .w(rems(24.0))
        .p_4()
        .gap_2();

    match row {
        Some(ToolSheetRow::Tool(tool)) => {
            box_el = box_el
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(c.foreground)
                        .child(tool.name.clone()),
                )
                .child(bp_muted_xs(tool.executable.clone().into(), c));
            if let Some(st) = ms.tool_prefix_status.get(&tool.id) {
                box_el = box_el.child(bp_muted(prefix_badge_label(st), c));
            }
            box_el = box_el.child(bp_muted_xs(t("bigpicture.mods.tools.controls_hint"), c));
        }
        Some(ToolSheetRow::PromoteOutput { tool_name, count }) => {
            box_el = box_el
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(c.foreground)
                        .child(format!("{} Output", tool_name.trim())),
                )
                .child(bp_muted(
                    t_args(
                        "ui.mod_tools.output_banner_other",
                        &[("tool", tool_name.as_str()), ("count", &count.to_string())],
                    ),
                    c,
                ));
        }
        None => {}
    }
    box_el.into_any_element()
}
