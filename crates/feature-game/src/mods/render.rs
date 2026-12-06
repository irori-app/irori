//! Section render helpers for [`ModsPanel`]: header, busy/running status
//! banner, deployment & script-extender options, empty state, and RAR hint.

use std::sync::atomic::Ordering;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{AnyElement, App, Context, IntoElement, ParentElement, Styled, div};
use irori_mods::DeployMethod;
use irori_services::{ModsView, ScriptExtender};
use irori_ui::i18n::{t, t_args};

use super::ModsPanel;
use crate::ops::{notify_success, open_path, run_reporting};

impl ModsPanel {
    pub(super) fn render_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let running = self.running(cx);
        let busy = self.is_busy();
        let theme = cx.theme();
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
        let entity = cx.entity();
        let browse_id = self.id.clone();
        let browse_store = Button::new("mods-browse-store")
            .primary()
            .small()
            .icon(IconName::Store)
            .label(t("game.mods.browse_store"))
            .on_click(move |_, window, cx| {
                irori_ui::hooks::open_mod_store(browse_id.clone(), window, cx);
            });
        let add = Button::new("mods-add")
            .outline()
            .small()
            .icon(IconName::Plus)
            .label(t("game.mods.add"))
            .disabled(running || busy)
            .dropdown_menu(move |menu, _, _| {
                let (file, store, nexus) = (entity.clone(), entity.clone(), entity.clone());
                menu.item(
                    PopupMenuItem::new(t("game.mods.add_file"))
                        .icon(IconName::FileArchive)
                        .on_click(move |_, window, cx| {
                            file.update(cx, |p, cx| p.add_from_file(window, cx))
                        }),
                )
                .item(
                    PopupMenuItem::new(match &community_name {
                        Some(name) => t_args("game.mods.add_thunderstore_for", &[("game", name)]),
                        None => t("game.mods.add_thunderstore"),
                    })
                    .icon(IconName::Globe)
                    .on_click(move |_, window, cx| {
                        store.update(cx, |p, cx| p.open_thunderstore(window, cx))
                    }),
                )
                .item(
                    PopupMenuItem::new(t("game.mods.add_nexus"))
                        .icon(IconName::Link)
                        .on_click(move |_, window, cx| {
                            nexus.update(cx, |p, cx| p.open_nexus(window, cx))
                        }),
                )
            });
        let folder = self.view.ready().map(|v| v.folder.clone());
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .items_center()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(div().text_lg().font_semibold().child(t("game.mods.title")))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child(summary),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_shrink_0()
                            .child(browse_store)
                            .child(add)
                            .when_some(folder, |row, dir| {
                                row.child(
                                    Button::new("mods-folder")
                                        .ghost()
                                        .small()
                                        .icon(IconName::FolderOpen)
                                        .tooltip(t("game.mods.open_folder"))
                                        .on_click(move |_, window, cx| {
                                            let dir = dir.clone();
                                            let make = dir.clone();
                                            run_reporting(
                                                window,
                                                cx,
                                                t("game.ops.open_failed"),
                                                async move {
                                                    tokio::fs::create_dir_all(&make).await?;
                                                    Ok(())
                                                },
                                                move |(), window, cx| open_path(dir, window, cx),
                                            )
                                            .detach();
                                        }),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(t("game.mods.help")),
            )
            .into_any_element()
    }

    pub(super) fn render_status(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme();
        if let Some(busy) = &self.busy {
            let fraction = busy.progress.as_ref().and_then(|p| p.fraction());
            let done = busy
                .progress
                .as_ref()
                .map(|p| p.done.load(Ordering::Relaxed))
                .unwrap_or(0);
            return Some(
                v_flex()
                    .gap_2()
                    .p_3()
                    .rounded(theme.radius_lg)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(gpui_kit::component::spinner::Spinner::new().small())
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
                                    div()
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(irori_core::util::format_bytes(done)),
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
            return Some(
                h_flex()
                    .gap_2()
                    .p_3()
                    .rounded(theme.radius_lg)
                    .bg(theme.secondary)
                    .items_center()
                    .child(
                        Icon::new(IconName::Play)
                            .small()
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .child(t("game.mods.applied_while_playing")),
                    )
                    .into_any_element(),
            );
        }
        None
    }

    pub(super) fn render_options(&self, view: &ModsView, cx: &mut Context<Self>) -> AnyElement {
        let running = self.running(cx);
        let extender = view
            .script_extender
            .clone()
            .map(|e| self.render_extender(e, running, cx));
        let theme = cx.theme();
        let links = view.list.method == DeployMethod::Links;
        let method_text = if view.overlay_available && !links {
            t("game.mods.method_overlay")
        } else {
            t("game.mods.method_links")
        };
        v_flex()
            .gap_3()
            .pt_4()
            .border_t_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .gap_2()
                    .items_start()
                    .child(
                        Icon::new(IconName::ShieldCheck)
                            .small()
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(method_text),
                    ),
            )
            .when(view.overlay_available, |col| {
                col.child(
                    Switch::new("mods-links")
                        .small()
                        .label(t("game.mods.use_links"))
                        .checked(links)
                        .disabled(running)
                        .on_change(cx.listener(|this, on: &bool, window, cx| {
                            this.set_method(*on, window, cx)
                        })),
                )
            })
            .children(extender)
            .when(view.rar_missing, |col| {
                col.child(render_rar_hint(view.seven_zip_command, cx))
            })
            .when(view.written_files > 0, |col| {
                col.child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(t_args(
                                    "game.mods.written_files",
                                    &[("count", &view.written_files.to_string())],
                                )),
                        )
                        .child(
                            Button::new("mods-clear-written")
                                .xsmall()
                                .ghost()
                                .label(t("game.mods.clear_written"))
                                .disabled(running)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.confirm_clear_written(window, cx)
                                })),
                        ),
                )
            })
            .into_any_element()
    }

    /// A Bethesda game: what Irori does with its plugin list, and starting
    /// it through its script extender.
    fn render_extender(
        &self,
        extender: ScriptExtender,
        running: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let name = extender.name;
        let status = if extender.steam {
            (extender.available || extender.in_use)
                .then(|| t_args("game.mods.extender_steam", &[("name", name)]))
        } else if extender.in_use {
            Some(t_args(
                "game.mods.extender_in_use",
                &[("name", name), ("loader", &extender.loader)],
            ))
        } else if extender.available {
            Some(t_args("game.mods.extender_available", &[("name", name)]))
        } else {
            None
        };
        let button = (!extender.steam && (extender.available || extender.in_use)).then(|| {
            let on = !extender.in_use;
            Button::new("mods-extender")
                .xsmall()
                .outline()
                .label(if on {
                    t_args("game.mods.extender_use", &[("name", name)])
                } else {
                    t("game.mods.extender_stop")
                })
                .disabled(running)
                .on_click(cx.listener(move |this, _, window, cx| this.set_extender(on, window, cx)))
        });
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .items_start()
                    .child(
                        Icon::new(IconName::Puzzle)
                            .small()
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(t("game.mods.plugins_note")),
                    ),
            )
            .when_some(status, |col, status| {
                col.child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .items_center()
                        .child(div().flex_1().min_w_0().text_xs().child(status))
                        .children(button),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let community = self
            .community()
            .filter(|c| c.supported())
            .map(|c| c.name.clone());
        v_flex()
            .items_center()
            .gap_3()
            .py_8()
            .px_4()
            .rounded(theme.radius_lg)
            .border_1()
            .border_dashed()
            .border_color(theme.border)
            .child(
                Icon::new(IconName::Puzzle)
                    .large()
                    .text_color(theme.muted_foreground),
            )
            .child(div().font_medium().child(t("game.mods.empty_title")))
            .child(
                div()
                    .text_sm()
                    .text_center()
                    .text_color(theme.muted_foreground)
                    .child(t("game.mods.empty_body")),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .justify_center()
                    .when_some(community, |row, name| {
                        row.child(
                            Button::new("mods-empty-thunderstore")
                                .primary()
                                .small()
                                .icon(IconName::Globe)
                                .label(t_args("game.mods.browse_community", &[("game", &name)]))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_thunderstore(window, cx)
                                })),
                        )
                    })
                    .child(
                        Button::new("mods-empty-file")
                            .outline()
                            .small()
                            .icon(IconName::FileArchive)
                            .label(t("game.mods.add_file"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.add_from_file(window, cx)),
                            ),
                    ),
            )
            .into_any_element()
    }
}

/// Rar mods need a program Irori doesn't ship: say which, and how to get it
/// here when the system is known.
fn render_rar_hint(command: Option<&'static str>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    v_flex()
        .gap_2()
        .p_3()
        .rounded(theme.radius_lg)
        .border_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .gap_2()
                .items_start()
                .child(
                    Icon::new(IconName::Info)
                        .small()
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(if command.is_some() {
                            t("game.mods.rar_missing")
                        } else {
                            t("game.mods.rar_missing_generic")
                        }),
                ),
        )
        .when_some(command, |col, command| {
            col.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .px_2()
                            .py_1()
                            .rounded(theme.radius)
                            .bg(theme.muted)
                            .font_family(theme.mono_font_family.clone())
                            .text_xs()
                            .child(command),
                    )
                    .child(
                        Button::new("mods-copy-7zip")
                            .xsmall()
                            .ghost()
                            .icon(IconName::Copy)
                            .label(t("game.mods.copy_command"))
                            .on_click(move |_, window, cx| {
                                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                    command.to_string(),
                                ));
                                notify_success(window, cx, t("game.mods.command_copied"));
                            }),
                    ),
            )
        })
        .into_any_element()
}
