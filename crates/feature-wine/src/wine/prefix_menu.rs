//! Overflow action menu for a prefix row in [`super::prefixes`]:
//! prefix-only Wine tools (Winetricks, Wine configuration, Registry Editor,
//! Run executable, Run installer, Stop Wine), Clone, Default toggle, Snapshots,
//! Backup, and Restore.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{App, IntoElement, PathPromptOptions, Styled as _, Window};
use irori_core::cmd_spec::CancellationToken;
use irori_services_prefixes::PrefixServiceExt as _;
use irori_ui::backend;
use irori_ui::i18n::t;

use super::clone_prefix_modal::open_clone_prefix_modal;
use super::ui::eid;
use crate::common::{notify_error, notify_success};

pub(super) struct PrefixRowMenuSpec {
    pub ix: usize,
    pub path: PathBuf,
    pub name: String,
    pub is_default: bool,
    pub include_default_item: bool,
    pub include_snapshots_item: bool,
}

fn spawn_prefix_tool_op(
    task: irori_ui::BackendTask<anyhow::Result<()>>,
    ok_msg: Option<gpui_kit::SharedString>,
    window: &mut Window,
    cx: &App,
) {
    window
        .spawn(cx, async move |cx| {
            let res = task.await;
            if let Err(e) = cx.update(|window, cx| match res {
                Ok(()) => {
                    if let Some(msg) = ok_msg {
                        notify_success(msg, window, cx);
                    }
                }
                Err(err) => notify_error(
                    t("manage.wine.prefixes.detail.tool_failed"),
                    &err,
                    window,
                    cx,
                ),
            }) {
                tracing::debug!("window closed before prefix tool finished: {e:#}");
            }
        })
        .detach();
}

fn append_wine_tool_items(
    menu: gpui_kit::component::menu::PopupMenu,
    path: &Path,
) -> gpui_kit::component::menu::PopupMenu {
    let p_wt = path.to_path_buf();
    let p_cfg = path.to_path_buf();
    let p_reg = path.to_path_buf();
    let p_exe = path.to_path_buf();
    let p_inst = path.to_path_buf();
    let p_stop = path.to_path_buf();
    menu.item(
        PopupMenuItem::new(t("manage.wine.prefixes.tool.winetricks"))
            .icon(IconName::Wrench)
            .on_click(move |_, window, cx| {
                let (b, p) = (backend(cx), p_wt.clone());
                let task = irori_ui::run(cx, async move {
                    b.run_prefix_winetricks(&p, Vec::new(), CancellationToken::new())
                        .await
                        .map(|_| ())
                });
                spawn_prefix_tool_op(task, None, window, cx);
            }),
    )
    .item(
        PopupMenuItem::new(t("manage.wine.prefixes.tool.winecfg"))
            .icon(IconName::SlidersHorizontal)
            .on_click(move |_, window, cx| {
                let (b, p) = (backend(cx), p_cfg.clone());
                let task = irori_ui::run(
                    cx,
                    async move { b.run_prefix_winecfg(&p).await.map(|_| ()) },
                );
                spawn_prefix_tool_op(task, None, window, cx);
            }),
    )
    .item(
        PopupMenuItem::new(t("manage.wine.prefixes.tool.regedit"))
            .icon(IconName::FileBraces)
            .on_click(move |_, window, cx| {
                let (b, p) = (backend(cx), p_reg.clone());
                let task = irori_ui::run(
                    cx,
                    async move { b.run_prefix_regedit(&p).await.map(|_| ()) },
                );
                spawn_prefix_tool_op(task, None, window, cx);
            }),
    )
    .item(
        PopupMenuItem::new(t("manage.wine.prefixes.detail.run_exe"))
            .icon(IconName::Play)
            .on_click(move |_, window, cx| {
                let rx = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some(t("manage.wine.prefixes.detail.pick_exe")),
                });
                let p = p_exe.clone();
                window
                    .spawn(cx, async move |cx| {
                        let Some(exe) = rx
                            .await
                            .ok()
                            .and_then(Result::ok)
                            .flatten()
                            .and_then(|mut v| v.pop())
                        else {
                            return;
                        };
                        if let Err(e) = cx.update(|window, cx| {
                            let (b, p) = (backend(cx), p.clone());
                            let task = irori_ui::run(cx, async move {
                                b.run_prefix_executable(&p, &exe, Vec::new())
                                    .await
                                    .map(|_| ())
                            });
                            spawn_prefix_tool_op(task, None, window, cx);
                        }) {
                            tracing::debug!("window closed before run_exe: {e:#}");
                        }
                    })
                    .detach();
            }),
    )
    .item(
        PopupMenuItem::new(t("manage.wine.prefixes.detail.run_installer"))
            .icon(IconName::Download)
            .on_click(move |_, window, cx| {
                let rx = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some(t("manage.wine.prefixes.detail.pick_installer")),
                });
                let p = p_inst.clone();
                window
                    .spawn(cx, async move |cx| {
                        let Some(inst) = rx
                            .await
                            .ok()
                            .and_then(Result::ok)
                            .flatten()
                            .and_then(|mut v| v.pop())
                        else {
                            return;
                        };
                        if let Err(e) = cx.update(|window, cx| {
                            let (b, p) = (backend(cx), p.clone());
                            let task = irori_ui::run(cx, async move {
                                b.run_prefix_installer(&p, &inst, CancellationToken::new())
                                    .await
                                    .map(|_| ())
                            });
                            spawn_prefix_tool_op(
                                task,
                                Some(t("manage.wine.prefixes.detail.installer_done")),
                                window,
                                cx,
                            );
                        }) {
                            tracing::debug!("window closed before run_installer: {e:#}");
                        }
                    })
                    .detach();
            }),
    )
    .item(
        PopupMenuItem::new(t("manage.wine.prefixes.tool.stop_wine"))
            .icon(IconName::Square)
            .on_click(move |_, window, cx| {
                let (b, p) = (backend(cx), p_stop.clone());
                let task = irori_ui::run(cx, async move { b.stop_prefix_wine(&p).await });
                spawn_prefix_tool_op(
                    task,
                    Some(t("manage.wine.prefixes.detail.wine_stopped")),
                    window,
                    cx,
                );
            }),
    )
    .separator()
}

pub(super) fn prefix_more_button(spec: PrefixRowMenuSpec) -> impl IntoElement {
    let PrefixRowMenuSpec {
        ix,
        path,
        name,
        is_default,
        include_default_item,
        include_snapshots_item,
    } = spec;
    Button::new(eid("prefix-more", ix))
        .ghost()
        .small()
        .rounded_full()
        .icon(IconName::Ellipsis)
        .tooltip(t("manage.wine.prefixes.actions"))
        .accessibility_label(t("manage.wine.prefixes.actions"))
        .dropdown_menu(move |mut menu, _, _| {
            let mut has_top = false;
            if !cfg!(windows) {
                menu = append_wine_tool_items(menu, &path);
            }

            if !cfg!(windows) {
                let cp = path.clone();
                let cn = name.clone();
                menu = menu.item(
                    PopupMenuItem::new(t("manage.wine.prefixes.clone.action"))
                        .icon(IconName::Copy)
                        .on_click(move |_, window, cx| {
                            open_clone_prefix_modal(cp.clone(), cn.clone(), window, cx);
                        }),
                );
                has_top = true;
            }
            if include_default_item {
                let dp = path.clone();
                let (label, icon) = if is_default {
                    (t("manage.wine.prefixes.clear_default"), IconName::X)
                } else {
                    (t("manage.wine.prefixes.set_default"), IconName::Star)
                };
                menu = menu.item(PopupMenuItem::new(label).icon(icon).on_click(
                    move |_, window, cx| {
                        let next = (!is_default).then(|| dp.to_string_lossy().into_owned());
                        irori_ui_dialogs::default_prefix_switch::request_default_prefix_switch(
                            next, None, window, cx,
                        );
                    },
                ));
                has_top = true;
            }
            if include_snapshots_item {
                let sp = path.clone();
                let sn = name.clone();
                menu = menu.item(
                    PopupMenuItem::new(t("manage.wine.prefixes.snapshots"))
                        .icon(IconName::Clock)
                        .on_click(move |_, window, cx| {
                            irori_ui::prefix_backup::open_prefix_snapshots_dialog(
                                sp.clone(),
                                Some(sn.clone()),
                                window,
                                cx,
                            );
                        }),
                );
                has_top = true;
            }
            if has_top {
                menu = menu.separator();
            }
            let bp = path.clone();
            let bn = name.clone();
            let rp = path.clone();
            menu.item(
                PopupMenuItem::new(t("manage.wine.prefixes.backup"))
                    .icon(IconName::FileArchive)
                    .on_click(move |_, window, cx| {
                        irori_ui::prefix_backup::open_backup_prefix_dialog(
                            bp.clone(),
                            Some(bn.clone()),
                            window,
                            cx,
                        );
                    }),
            )
            .item(
                PopupMenuItem::new(t("manage.wine.prefixes.restore"))
                    .icon(IconName::ArchiveRestore)
                    .on_click(move |_, window, cx| {
                        irori_ui::prefix_backup::open_restore_prefix_picker(
                            Some(rp.clone()),
                            None,
                            window,
                            cx,
                        );
                    }),
            )
        })
}
