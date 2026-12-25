//! Gamepad-first Installed quick-actions strip and Advanced Deployment sheet
//! (`Check updates`, `Sort LOOT`, `Reset LOOT`, `Deploy mode`, `Linux case-alias
//! symlinks`, per-mod `Deploy to root`, and jump to `Mod Tools`).

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_services_mods::ModDeployMethod;
use irori_services_mods::ModsServiceExt as _;
use irori_services_mods::mod_batch::deploy_method_key;
use irori_ui::i18n::{t, t_args};

use super::ModStoreState;
use super::types::{InstalledModEntry, ModOverlaySheet, ModStoreFocus, is_ultrawide};
use crate::BpStoreView;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::nav_sound::Cue;
use irori_ui_bigpicture::row_helpers::{
    bp_centered_overlay, bp_h_box, bp_muted, bp_muted_xs, bp_tag, bp_title, bp_v_box,
};
use irori_ui_bigpicture::tab_rail::bp_modal_surface;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InstalledBarAction {
    CheckUpdates,
    LootSort,
    Advanced,
    ModTools,
}

#[derive(Debug, Clone)]
pub(super) enum AdvancedRow {
    CheckUpdates,
    LootSort,
    LootReset,
    DeployMethod(ModDeployMethod),
    CaseAliases(bool),
    DeployToRoot {
        mod_id: String,
        mod_name: String,
        enabled: bool,
    },
    OpenTools,
}

impl ModStoreState {
    pub(super) fn installed_bar_actions(&self) -> Vec<InstalledBarAction> {
        let mut out = vec![InstalledBarAction::CheckUpdates];
        if self
            .mods_view
            .as_ref()
            .and_then(|v| v.plugins_sorted)
            .is_some()
        {
            out.push(InstalledBarAction::LootSort);
        }
        out.push(InstalledBarAction::Advanced);
        out.push(InstalledBarAction::ModTools);
        out
    }

    pub(super) fn focused_local_mod(&self) -> Option<(String, String, bool)> {
        let indices = self.filtered_installed_indices();
        let &real = indices.get(self.ix)?;
        match self.installed_items.get(real)? {
            InstalledModEntry::Local { entry, .. } => {
                Some((entry.id.clone(), entry.name.clone(), entry.deploy_to_root))
            }
            InstalledModEntry::Workshop(_) => None,
        }
    }

    pub(super) fn advanced_rows(&self) -> Vec<AdvancedRow> {
        let mut rows = vec![AdvancedRow::CheckUpdates];
        if let Some(view) = &self.mods_view {
            if let Some(sorted) = view.plugins_sorted {
                rows.push(AdvancedRow::LootSort);
                if sorted {
                    rows.push(AdvancedRow::LootReset);
                }
            }
            rows.push(AdvancedRow::DeployMethod(view.list.method));
            if cfg!(target_os = "linux") {
                rows.push(AdvancedRow::CaseAliases(view.list.case_alias_symlinks));
            }
        } else {
            rows.push(AdvancedRow::DeployMethod(ModDeployMethod::Auto));
            if cfg!(target_os = "linux") {
                rows.push(AdvancedRow::CaseAliases(false));
            }
        }
        if let Some((mod_id, mod_name, enabled)) = self.focused_local_mod() {
            rows.push(AdvancedRow::DeployToRoot {
                mod_id,
                mod_name,
                enabled,
            });
        }
        rows.push(AdvancedRow::OpenTools);
        rows
    }
}

fn next_deploy_method(current: ModDeployMethod, overlay_available: bool) -> ModDeployMethod {
    match current {
        ModDeployMethod::Auto if cfg!(target_os = "linux") && overlay_available => {
            ModDeployMethod::Vfs
        }
        ModDeployMethod::Auto | ModDeployMethod::Vfs => ModDeployMethod::Hardlinks,
        ModDeployMethod::Hardlinks => ModDeployMethod::Symlinks,
        ModDeployMethod::Symlinks => ModDeployMethod::Auto,
    }
}

impl BpStoreView {
    pub(super) fn render_installed_action_bar(
        &self,
        ms: &ModStoreState,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let actions = ms.installed_bar_actions();
        let active_ix = match ms.focus {
            ModStoreFocus::InstalledBar(ix) => Some(ix.min(actions.len().saturating_sub(1))),
            _ => None,
        };
        let update_count = ms.updates.len();
        let tools_count = ms.mods_view.as_ref().map_or(0, |v| v.list.tools.len());

        h_flex()
            .id("bp-mods-installed-bar")
            .debug_selector(|| "bp-mods-installed-bar".into())
            .w_full()
            .flex_wrap()
            .gap_2()
            .children(actions.into_iter().enumerate().map(|(ix, action)| {
                let focused = active_ix == Some(ix);
                let (id, icon, label, badge, busy) = match action {
                    InstalledBarAction::CheckUpdates => (
                        "bp-mods-act-updates",
                        IconName::RefreshCw,
                        t("bigpicture.mods.check_updates"),
                        (update_count > 0).then(|| SharedString::from(update_count.to_string())),
                        ms.checking_updates,
                    ),
                    InstalledBarAction::LootSort => (
                        "bp-mods-act-loot",
                        IconName::ArrowDownUp,
                        t("bigpicture.mods.loot_sort"),
                        None,
                        ms.sorting_loot,
                    ),
                    InstalledBarAction::Advanced => (
                        "bp-mods-act-advanced",
                        IconName::SlidersHorizontal,
                        t("bigpicture.mods.advanced_btn"),
                        None,
                        false,
                    ),
                    InstalledBarAction::ModTools => (
                        "bp-mods-act-tools",
                        IconName::Wrench,
                        t("bigpicture.mods.tools_btn"),
                        (tools_count > 0).then(|| SharedString::from(tools_count.to_string())),
                        false,
                    ),
                };
                let (bg, bd, fg) = if focused {
                    (c.primary, c.primary, c.primary_foreground)
                } else {
                    (
                        c.foreground.opacity(0.07),
                        c.foreground.opacity(0.12),
                        c.foreground,
                    )
                };
                bp_h_box(0.6, bg, bd)
                    .id(id)
                    .debug_selector(move || id.to_string())
                    .role(Role::Button)
                    .px_3()
                    .py_1p5()
                    .gap_1p5()
                    .cursor_pointer()
                    .text_xs()
                    .font_semibold()
                    .text_color(fg)
                    .child(if busy {
                        Spinner::new().into_any_element()
                    } else {
                        Icon::new(icon).xsmall().into_any_element()
                    })
                    .child(label)
                    .when_some(badge, |d, b| {
                        d.child(bp_tag(
                            b,
                            if focused {
                                c.primary_foreground.opacity(0.22)
                            } else {
                                c.primary.opacity(0.24)
                            },
                            fg,
                        ))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.with_mod_store(|ms| ms.focus = ModStoreFocus::InstalledBar(ix));
                        this.trigger_installed_bar_action(action, window, cx);
                        this.refocus(window, cx);
                    }))
            }))
            .into_any_element()
    }

    pub(super) fn trigger_installed_bar_action(
        &mut self,
        action: InstalledBarAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.emit_cue(Cue::Confirm, cx);
        match action {
            InstalledBarAction::CheckUpdates => self.bp_check_mod_updates(window, cx),
            InstalledBarAction::LootSort => self.bp_sort_plugins_loot(window, cx),
            InstalledBarAction::Advanced => {
                self.with_mod_store(|ms| ms.sheet = Some(ModOverlaySheet::Advanced { ix: 0 }));
                cx.notify();
            }
            InstalledBarAction::ModTools => {
                self.with_mod_store(|ms| {
                    ms.sheet = Some(ModOverlaySheet::Tools {
                        ix: 0,
                        confirm_tool_id: None,
                        confirm_ix: 0,
                    });
                });
                cx.notify();
            }
        }
    }

    pub(super) fn advanced_sheet_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((cur, rows)) = self.mod_store.as_ref().and_then(|ms| match &ms.sheet {
            Some(ModOverlaySheet::Advanced { ix }) => Some((*ix, ms.advanced_rows())),
            _ => None,
        }) else {
            return false;
        };
        let last = rows.len().saturating_sub(1);
        match input {
            GamepadInput::Up => {
                let next = cur.saturating_sub(1);
                self.with_mod_store(|ms| ms.sheet = Some(ModOverlaySheet::Advanced { ix: next }));
                self.emit_cue(if next == cur { Cue::Bump } else { Cue::Move }, cx);
            }
            GamepadInput::Down => {
                let next = (cur + 1).min(last);
                self.with_mod_store(|ms| ms.sheet = Some(ModOverlaySheet::Advanced { ix: next }));
                self.emit_cue(if next == cur { Cue::Bump } else { Cue::Move }, cx);
            }
            GamepadInput::Confirm => {
                if let Some(row) = rows.get(cur).cloned() {
                    self.activate_advanced_row(row, window, cx);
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

    fn activate_advanced_row(
        &mut self,
        row: AdvancedRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game_id) = self.current_mod_game_id() else {
            return;
        };
        self.emit_cue(Cue::Confirm, cx);
        match row {
            AdvancedRow::CheckUpdates => self.bp_check_mod_updates(window, cx),
            AdvancedRow::LootSort => self.bp_sort_plugins_loot(window, cx),
            AdvancedRow::LootReset => self.bp_reset_plugins_loot(window, cx),
            AdvancedRow::DeployMethod(cur) => {
                let overlay_ok = self
                    .mod_store
                    .as_ref()
                    .and_then(|ms| ms.mods_view.as_ref())
                    .is_some_and(|v| v.overlay_available);
                let next = next_deploy_method(cur, overlay_ok);
                let b = irori_ui::backend(cx);
                let task = irori_ui::run(cx, async move { b.set_mod_method(&game_id, next).await });
                self.spawn_mod_mutation(
                    "bp-adv-method".into(),
                    t("bigpicture.mods.adv.deploy_mode").to_string(),
                    None,
                    task,
                    window,
                    cx,
                );
            }
            AdvancedRow::CaseAliases(cur) => {
                let next = !cur;
                let b = irori_ui::backend(cx);
                let task = irori_ui::run(cx, async move {
                    b.set_mod_case_alias_symlinks(&game_id, next).await
                });
                self.spawn_mod_mutation(
                    "bp-adv-aliases".into(),
                    t("bigpicture.mods.adv.case_aliases").to_string(),
                    None,
                    task,
                    window,
                    cx,
                );
            }
            AdvancedRow::DeployToRoot {
                mod_id,
                mod_name,
                enabled,
            } => {
                let next = !enabled;
                let b = irori_ui::backend(cx);
                let task = irori_ui::run(cx, async move {
                    b.set_mod_deploy_to_root(&game_id, &mod_id, next).await?;
                    Ok(())
                });
                self.spawn_mod_mutation("bp-adv-root".into(), mod_name, None, task, window, cx);
            }
            AdvancedRow::OpenTools => {
                self.with_mod_store(|ms| {
                    ms.sheet = Some(ModOverlaySheet::Tools {
                        ix: 0,
                        confirm_tool_id: None,
                        confirm_ix: 0,
                    });
                });
            }
        }
    }

    pub(super) fn render_advanced_sheet(
        &self,
        ms: &ModStoreState,
        cur: usize,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows = ms.advanced_rows();
        let cur = cur.min(rows.len().saturating_sub(1));
        let wide = is_ultrawide(m);
        let sheet_w = if wide {
            64.0_f32.min((m.width - 4.0).max(36.0))
        } else {
            36.0_f32.min((m.width - 3.0).max(24.0))
        };

        let list = v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .children(rows.iter().enumerate().map(|(ix, row)| {
                let focused = ix == cur;
                let (label, value, _) = describe_advanced_row(row, ms);
                let row_clone = row.clone();
                let (bg, bd, fg) = if focused {
                    (c.primary, c.primary, c.primary_foreground)
                } else {
                    (
                        c.foreground.opacity(0.06),
                        c.foreground.opacity(0.11),
                        c.foreground,
                    )
                };
                bp_h_box(0.65, bg, bd)
                    .id(SharedString::from(format!("bp-adv-row-{ix}")))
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
                    .child(div().min_w_0().truncate().child(label))
                    .when_some(value, |d, val| {
                        d.child(bp_tag(
                            val,
                            if focused {
                                c.primary_foreground.opacity(0.20)
                            } else {
                                c.foreground.opacity(0.10)
                            },
                            fg,
                        ))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.with_mod_store(|ms| {
                            ms.sheet = Some(ModOverlaySheet::Advanced { ix });
                        });
                        this.activate_advanced_row(row_clone.clone(), window, cx);
                        this.refocus(window, cx);
                    }))
            }));

        let detail_text = rows
            .get(cur)
            .map(|r| describe_advanced_row(r, ms).2)
            .unwrap_or_default();

        let body: AnyElement = if wide {
            h_flex()
                .w_full()
                .gap_4()
                .items_start()
                .child(list)
                .child(
                    bp_v_box(0.75, c.foreground.opacity(0.05), c.foreground.opacity(0.10))
                        .w(rems(22.0))
                        .p_4()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(c.foreground)
                                .child(t("bigpicture.mods.adv.details_heading")),
                        )
                        .child(bp_muted(detail_text, c)),
                )
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_3()
                .child(list)
                .child(bp_muted_xs(detail_text, c))
                .into_any_element()
        };

        let sheet = bp_v_box(
            1.05,
            bp_modal_surface(c, 0.97, 0.98, cx),
            c.foreground.opacity(0.14),
        )
        .id("bp-mod-advanced-sheet")
        .debug_selector(|| "bp-mod-advanced-sheet".into())
        .role(Role::Dialog)
        .w(rems(sheet_w))
        .p_6()
        .gap_4()
        .shadow_2xl()
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(bp_title(t("bigpicture.mods.adv.title"), c).font_bold())
        .child(body);

        div()
            .absolute()
            .inset_0()
            .bg(c.background.opacity(0.62))
            .child(bp_centered_overlay(
                "bp-mod-advanced-in",
                sheet.into_any_element(),
            ))
            .into_any_element()
    }
}

fn describe_advanced_row(
    row: &AdvancedRow,
    ms: &ModStoreState,
) -> (SharedString, Option<SharedString>, SharedString) {
    match row {
        AdvancedRow::CheckUpdates => {
            let count = ms.updates.len();
            let val = if ms.checking_updates {
                Some(t("bigpicture.mods.checking"))
            } else if count > 0 {
                Some(t_args(
                    "bigpicture.mods.updates_count",
                    &[("count", &count.to_string())],
                ))
            } else {
                None
            };
            (
                t("bigpicture.mods.check_updates"),
                val,
                t("bigpicture.mods.adv.check_updates_help"),
            )
        }
        AdvancedRow::LootSort => (
            t("bigpicture.mods.loot_sort"),
            ms.sorting_loot.then(|| t("bigpicture.mods.sorting")),
            t("bigpicture.mods.adv.loot_sort_help"),
        ),
        AdvancedRow::LootReset => (
            t("bigpicture.mods.loot_reset"),
            None,
            t("bigpicture.mods.adv.loot_reset_help"),
        ),
        AdvancedRow::DeployMethod(method) => (
            t("bigpicture.mods.adv.deploy_mode"),
            Some(t(deploy_method_key(*method))),
            t("bigpicture.mods.adv.deploy_mode_help"),
        ),
        AdvancedRow::CaseAliases(on) => (
            t("bigpicture.mods.adv.case_aliases"),
            Some(t(if *on {
                "bigpicture.mods.on"
            } else {
                "bigpicture.mods.off"
            })),
            t("bigpicture.mods.adv.case_aliases_help"),
        ),
        AdvancedRow::DeployToRoot {
            mod_name, enabled, ..
        } => (
            t_args(
                "bigpicture.mods.adv.deploy_root_for",
                &[("name", mod_name.as_str())],
            ),
            Some(t(if *enabled {
                "bigpicture.mods.on"
            } else {
                "bigpicture.mods.off"
            })),
            t("bigpicture.mods.adv.deploy_root_help"),
        ),
        AdvancedRow::OpenTools => (
            t("bigpicture.mods.tools_btn"),
            ms.mods_view
                .as_ref()
                .filter(|v| !v.list.tools.is_empty())
                .map(|v| SharedString::from(v.list.tools.len().to_string())),
            t("bigpicture.mods.adv.tools_help"),
        ),
    }
}
