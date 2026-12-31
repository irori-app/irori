//! Section render helpers for [`ModsPanel`]: header, busy/running status
//! banner, deployment & script-extender options, empty state, and RAR hint.

use std::sync::atomic::Ordering;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement as _, Styled, Window, div, rems, transparent_black,
};
use irori_mods::DeployMethod;
use irori_services_mods::{
    ModsServiceExt as _, ModsView, ScriptExtender, UnityLoader, UnityModLoader,
};
use irori_ui::components::{CAPSULE_RADIUS, PillTone, status_banner};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_strong, surface, surface_box, surface_inset};
use irori_ui::theme::UiColors;

use super::helpers::{notify_success, open_path, run_reporting};
use super::{ModsPanel, btn_ghost, btn_outline, btn_primary, icon_note, muted_sm, muted_xs};

impl ModsPanel {
    pub(super) fn render_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let (running, busy) = (self.running(cx), self.is_busy());
        let (total, on) = self
            .view
            .ready()
            .map(|v| {
                (
                    v.list.mods.len(),
                    v.list.mods.iter().filter(|m| m.enabled).count(),
                )
            })
            .unwrap_or((0, 0));
        let summary = if total == 0 {
            t("game.mods.summary_none")
        } else {
            t_args(
                "game.mods.summary",
                &[("enabled", &on.to_string()), ("total", &total.to_string())],
            )
        };
        let community_name = self.community().map(|c| c.name.clone());
        let (entity, browse_id) = (cx.entity(), self.id.clone());
        let browse_store = btn_primary("mods-browse-store", t("game.mods.browse_store"))
            .icon(IconName::Store)
            .on_click(move |_, w, cx| irori_ui::hooks::open_mod_store(browse_id.clone(), w, cx));
        let add = btn_outline("mods-add", t("game.mods.add"))
            .icon(IconName::Plus)
            .disabled(running || busy)
            .dropdown_menu(move |menu, _, _| {
                let item =
                    |label, icon, f: fn(&mut ModsPanel, &mut Window, &mut Context<ModsPanel>)| {
                        let e = entity.clone();
                        PopupMenuItem::new(label)
                            .icon(icon)
                            .on_click(move |_, w, cx| e.update(cx, |p, cx| f(p, w, cx)))
                    };
                let ts_label = match &community_name {
                    Some(name) => t_args("game.mods.add_thunderstore_for", &[("game", name)]),
                    None => t("game.mods.add_thunderstore"),
                };
                menu.item(item(
                    t("game.mods.add_file"),
                    IconName::FileArchive,
                    ModsPanel::add_from_file,
                ))
                .item(item(
                    ts_label,
                    IconName::Globe,
                    ModsPanel::open_thunderstore,
                ))
                .item(item(
                    t("game.mods.add_nexus"),
                    IconName::Link,
                    ModsPanel::open_nexus,
                ))
                .item(item(
                    t("game.mods.add_collection"),
                    IconName::Package,
                    ModsPanel::open_collections,
                ))
            });
        let bulk_select_btn = self.render_bulk_select_button(running || busy, cx);
        let folder_btn = self.view.ready().map(|v| {
            let dir = v.folder.clone();
            Button::new("mods-folder")
                .ghost()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::FolderOpen)
                .tooltip(t("game.mods.open_folder"))
                .on_click(move |_, w, cx| {
                    let (dir, make) = (dir.clone(), dir.clone());
                    run_reporting(
                        w,
                        cx,
                        t("game.ops.open_failed"),
                        async move {
                            tokio::fs::create_dir_all(&make).await?;
                            Ok(())
                        },
                        move |(), w, cx| open_path(dir, w, cx),
                    )
                    .detach();
                })
        });
        let collection_pill = crate::collection_modal::render_active_collection_pill(
            "game-coll-pill",
            &self.id,
            false,
            cx,
        );
        let entity_dismiss = cx.entity().downgrade();
        let tool_output_banner = self.tool_output.as_ref().map(|(tool_name, delta)| {
            crate::mod_tools_modal::render_tool_output_banner(
                "game-tool-output",
                self.id.clone(),
                tool_name.clone(),
                *delta,
                move |_, cx| {
                    let _ok = entity_dismiss.update(cx, |this, cx| {
                        this.tool_output = None;
                        cx.notify();
                    });
                },
                cx,
            )
        });
        let empty = self.view.ready().is_some() && total == 0;
        let recomp_pill = self.recomp_hint.as_ref().map(|hint| {
            crate::recomp::render_recomp_loader_pill("game-mods-recomp-loader-pill", hint, cx)
        });
        let recomp_portable_banner = self.recomp_hint.as_ref().and_then(|hint| {
            crate::recomp::render_recomp_portable_banner(
                "game-mods-recomp-portable-banner",
                hint,
                cx,
            )
        });
        surface_box(cx)
            .p_4()
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .children(collection_pill)
            .children(tool_output_banner)
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .items_center()
                    .child(crate::collection_tile::mods_emblem(IconName::Puzzle, cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        div().text_lg().font_semibold().child(t("game.mods.title")),
                                    )
                                    .children(recomp_pill),
                            )
                            .child(muted_sm(summary, cx)),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .children(bulk_select_btn)
                            .when(!empty, |r| r.child(browse_store))
                            .child(add)
                            .children(folder_btn),
                    ),
            )
            .child(muted_xs(t("game.mods.help"), cx))
            .children(recomp_portable_banner)
            .into_any_element()
    }

    pub(super) fn render_status(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(busy) = &self.busy {
            let fraction = busy.progress.as_ref().and_then(|p| p.fraction());
            let done = busy
                .progress
                .as_ref()
                .map(|p| p.done.load(Ordering::Relaxed))
                .unwrap_or(0);
            return Some(
                surface(cx)
                    .p_3()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(Spinner::new().small())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .child(busy.label.clone()),
                            )
                            .when(done > 0, |row| {
                                row.child(
                                    muted_xs(irori_core::util::format_bytes(done), cx)
                                        .flex_shrink_0(),
                                )
                            }),
                    )
                    .when_some(fraction, |col, f| {
                        col.child(Progress::new("mods-progress").value(f * 100.))
                    })
                    .into_any_element(),
            );
        }
        if self.running(cx) && self.view.ready().is_some_and(|v| v.list.any_enabled()) {
            return Some(status_banner(
                ElementId::Name("mods-running-banner".into()),
                IconName::Play,
                PillTone::Info,
                t("game.mods.applied_while_playing"),
                None,
                cx,
            ));
        }
        None
    }

    pub(super) fn render_options(&self, view: &ModsView, cx: &mut Context<Self>) -> AnyElement {
        let running = self.running(cx);
        let extender = view
            .script_extender
            .clone()
            .map(|e| self.render_extender(e, running, cx));
        let unity_loader = view
            .unity_loader
            .clone()
            .map(|u| self.render_unity_loader(u, running, cx));
        let method_text = match view.list.method {
            DeployMethod::Auto if view.overlay_available => t("game.mods.method_overlay"),
            DeployMethod::Vfs => t("game.mods.method_overlay"),
            DeployMethod::Symlinks => t("game.mods.method_symlinks"),
            DeployMethod::Auto | DeployMethod::Hardlinks => t("game.mods.method_links"),
        };
        let methods: Vec<DeployMethod> = if cfg!(target_os = "linux") {
            vec![
                DeployMethod::Auto,
                DeployMethod::Vfs,
                DeployMethod::Hardlinks,
                DeployMethod::Symlinks,
            ]
        } else {
            vec![
                DeployMethod::Auto,
                DeployMethod::Hardlinks,
                DeployMethod::Symlinks,
            ]
        };
        let method_bar =
            h_flex()
                .flex_wrap()
                .items_center()
                .gap_1p5()
                .children(methods.into_iter().map(|m| {
                    let active = view.list.method == m;
                    let disabled = running || (m == DeployMethod::Vfs && !view.overlay_available);
                    let label = crate::mod_tools_modal::deploy_method_label(m);
                    let id = ElementId::Name(format!("mods-method-{m:?}").into());
                    let btn = if active {
                        btn_primary(id, label)
                    } else {
                        btn_outline(id, label)
                    };
                    btn.xsmall()
                        .disabled(disabled)
                        .on_click(cx.listener(move |this, _, w, cx| this.set_method(m, w, cx)))
                }));
        let tools_count = view.list.tools.len();
        let tools_label = if tools_count == 0 {
            t("game.mods.mod_tools")
        } else {
            t_args(
                "game.mods.mod_tools_count",
                &[("count", &tools_count.to_string())],
            )
        };
        let tools_btn = btn_outline("mods-open-tools", tools_label)
            .xsmall()
            .icon(IconName::Wrench)
            .on_click(cx.listener(|this, _, w, cx| this.open_mod_tools(w, cx)));
        let clear_row = (view.written_files > 0).then(|| {
            let label = t_args(
                "game.mods.written_files",
                &[("count", &view.written_files.to_string())],
            );
            let gid_promote = self.id.clone();
            h_flex()
                .gap_2()
                .flex_wrap()
                .items_center()
                .child(muted_xs(label, cx).flex_1().min_w_0())
                .child(
                    btn_outline("mods-promote-written", t("game.mods.promote_written"))
                        .xsmall()
                        .disabled(running)
                        .on_click(move |_, w, cx| {
                            let b = irori_ui::backend(cx).clone();
                            let gid = gid_promote.clone();
                            run_reporting(
                                w,
                                cx,
                                t("game.mods.change_failed"),
                                async move {
                                    b.promote_written_to_mod(&gid, "Mod Tool").await?;
                                    Ok(())
                                },
                                |(), w, cx| {
                                    notify_success(t("game.mods.promoted_written"), w, cx);
                                },
                            )
                            .detach();
                        }),
                )
                .child(
                    btn_ghost("mods-clear-written", t("game.mods.clear_written"))
                        .xsmall()
                        .disabled(running)
                        .on_click(cx.listener(|this, _, w, cx| this.confirm_clear_written(w, cx))),
                )
        });
        v_flex()
            .gap_3()
            .pt_4()
            .border_t_1()
            .border_color(UiColors::of(cx).hairline)
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap_2()
                    .child(icon_note(IconName::ShieldCheck, method_text, cx))
                    .child(tools_btn),
            )
            .child(method_bar)
            .when(cfg!(target_os = "linux"), |col| {
                col.child(
                    Switch::new("mods-case-aliases")
                        .small()
                        .label(t("game.mods.case_alias_symlinks"))
                        .checked(view.list.case_alias_symlinks)
                        .disabled(running)
                        .on_change(
                            cx.listener(|this, on: &bool, w, cx| this.set_case_aliases(*on, w, cx)),
                        ),
                )
            })
            .children(extender)
            .children(unity_loader)
            .when(view.rar_missing, |col| {
                col.child(render_rar_hint(view.seven_zip_command, cx))
            })
            .children(clear_row)
            .into_any_element()
    }

    fn render_extender(
        &self,
        extender: ScriptExtender,
        running: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = extender.name;
        let status = if extender.steam {
            t_args("game.mods.extender_steam", &[("name", name)])
        } else if extender.in_use {
            t_args(
                "game.mods.extender_in_use",
                &[("name", name), ("loader", &extender.loader)],
            )
        } else if extender.available {
            t_args("game.mods.extender_available", &[("name", name)])
        } else {
            t_args(
                "game.mods.extender_missing",
                &[("loader", &extender.loader)],
            )
        };
        let disabled = running || extender.steam || (!extender.available && !extender.in_use);
        let toggle = Switch::new("mods-extender")
            .small()
            .label(t_args("game.mods.extender_use", &[("name", name)]))
            .checked(extender.in_use)
            .disabled(disabled)
            .on_change(cx.listener(|this, on: &bool, w, cx| this.set_extender(*on, w, cx)));
        v_flex()
            .debug_selector(|| "mods-extender-section".into())
            .gap_2()
            .child(icon_note(IconName::Puzzle, t("game.mods.plugins_note"), cx))
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .child(toggle)
                    .child(muted_xs(status, cx).flex_1().min_w_0()),
            )
            .into_any_element()
    }

    fn render_unity_loader(
        &self,
        loader: UnityLoader,
        running: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let th = cx.theme();
        let (bg, secondary, fg, muted_fg, primary, hover_bg) = (
            th.background,
            th.secondary,
            th.foreground,
            th.muted_foreground,
            th.primary,
            th.secondary_hover,
        );
        let border = hairline_strong(cx);
        let active_fg = legible(primary, &[bg, secondary], TEXT_CONTRAST, cx);
        let tip = t("game.mods.unity_loader_tip");
        let note: Option<SharedString> = match loader.active {
            UnityModLoader::BepInEx if !loader.bepinex_installed => Some(t_args(
                "game.mods.unity_loader_missing",
                &[("name", "BepInEx")],
            )),
            UnityModLoader::MelonLoader if !loader.melonloader_installed => Some(t_args(
                "game.mods.unity_loader_missing",
                &[("name", "MelonLoader")],
            )),
            _ => match (loader.bepinex_installed, loader.melonloader_installed) {
                (true, true) => Some(t_args(
                    "game.mods.unity_loader_detected",
                    &[("name", "BepInEx · MelonLoader")],
                )),
                (true, false) => Some(t_args(
                    "game.mods.unity_loader_detected",
                    &[("name", "BepInEx")],
                )),
                (false, true) => Some(t_args(
                    "game.mods.unity_loader_detected",
                    &[("name", "MelonLoader")],
                )),
                (false, false) => None,
            },
        };
        let options: [(&'static str, SharedString, UnityModLoader); 3] = [
            (
                "mods-unity-loader-off",
                t("game.mods.unity_loader_off"),
                UnityModLoader::Off,
            ),
            (
                "mods-unity-loader-bepinex",
                SharedString::new_static("BepInEx"),
                UnityModLoader::BepInEx,
            ),
            (
                "mods-unity-loader-melonloader",
                SharedString::new_static("MelonLoader"),
                UnityModLoader::MelonLoader,
            ),
        ];
        let mut rail = h_flex()
            .w(rems(18.))
            .max_w_full()
            .min_w_0()
            .p_1()
            .rounded_full()
            .gap_1()
            .bg(bg)
            .border_1()
            .border_color(border)
            .when(running, |d| d.opacity(0.5));
        for (id, label, choice) in options {
            let selected = loader.active == choice;
            rail = rail.child(
                h_flex()
                    .id(ElementId::Name(id.into()))
                    .debug_selector(move || id.into())
                    .flex_1()
                    .w_0()
                    .min_w_0()
                    .min_h(rems(1.75))
                    .items_center()
                    .justify_center()
                    .px_2()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .text_xs()
                    .when(!running, |d| d.cursor_pointer().keyboard_focusable(cx))
                    .when(selected, |d| {
                        d.bg(primary.opacity(0.18))
                            .border_color(primary)
                            .text_color(active_fg)
                            .font_semibold()
                    })
                    .when(!selected, |d| {
                        d.border_color(transparent_black())
                            .text_color(muted_fg)
                            .when(!running, |d| {
                                d.hover(move |s| s.bg(hover_bg).text_color(fg))
                            })
                    })
                    .child(div().min_w_0().truncate().child(label))
                    .when(!running, |d| {
                        d.on_click(cx.listener(move |this, _, w, cx| {
                            if !selected {
                                this.set_unity_loader(choice, w, cx);
                            }
                        }))
                    }),
            );
        }
        v_flex()
            .debug_selector(|| "mods-unity-loader-section".into())
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .id("mods-unity-loader-label")
                            .gap_1p5()
                            .items_center()
                            .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .child(t("game.mods.unity_loader_label")),
                            )
                            .child(
                                gpui_kit::component::Icon::new(IconName::Info)
                                    .xsmall()
                                    .text_color(c.muted),
                            ),
                    )
                    .child(rail),
            )
            .when_some(note, |col, text| col.child(muted_xs(text, cx)))
            .into_any_element()
    }

    pub(super) fn render_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let id = self.id.clone();
        let browse = btn_primary("mods-browse-store", t("game.mods.browse_store"))
            .icon(IconName::Store)
            .on_click(move |_, w, cx| irori_ui::hooks::open_mod_store(id.clone(), w, cx));
        let ts_btn = self.community().filter(|c| c.supported()).map(|c| {
            btn_outline(
                "mods-empty-thunderstore",
                t_args("game.mods.browse_community", &[("game", &c.name)]),
            )
            .icon(IconName::Globe)
            .on_click(cx.listener(|this, _, w, cx| this.open_thunderstore(w, cx)))
        });
        let file_btn = btn_outline("mods-empty-file", t("game.mods.add_file"))
            .icon(IconName::FileArchive)
            .disabled(self.running(cx) || self.is_busy())
            .on_click(cx.listener(|this, _, w, cx| this.add_from_file(w, cx)));
        surface_box(cx)
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .py_8()
            .px_4()
            .child(
                div()
                    .text_lg()
                    .font_semibold()
                    .child(t("game.mods.empty_title")),
            )
            .child(
                muted_sm(t("game.mods.empty_body"), cx)
                    .text_center()
                    .max_w(gpui_kit::rems(32.)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .justify_center()
                    .child(browse)
                    .child(file_btn)
                    .children(ts_btn),
            )
            .into_any_element()
    }
}

/// Rar mods need a program Irori doesn't ship: say which, and how to get it
/// here when the system is known.
fn render_rar_hint(command: Option<&'static str>, cx: &App) -> AnyElement {
    let mono = cx.theme().mono_font_family.clone();
    let msg = if command.is_some() {
        t("game.mods.rar_missing")
    } else {
        t("game.mods.rar_missing_generic")
    };
    let copy_row = command.map(|cmd| {
        let btn = btn_ghost("mods-copy-7zip", t("game.mods.copy_command"))
            .xsmall()
            .icon(IconName::Copy)
            .on_click(move |_, w, cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(cmd.to_string()));
                notify_success(t("game.mods.command_copied"), w, cx);
            });
        h_flex()
            .gap_2()
            .items_center()
            .child(
                surface_inset(cx)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .px_2()
                    .py_1()
                    .font_family(mono)
                    .text_xs()
                    .child(cmd),
            )
            .child(btn)
    });
    surface(cx)
        .p_3()
        .gap_2()
        .child(icon_note(IconName::Info, msg, cx))
        .children(copy_row)
        .into_any_element()
}
