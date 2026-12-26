//! Async backend actions for Big Picture's Mod Hub: update checks, LOOT
//! sorting, prefix checks, runtime installs, Mod Tool launch, and `.written/`
//! output promotion.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, Window};
use irori_core::Event;
use irori_services_mods::ModsServiceExt as _;
use irori_ui::i18n::{t, t_args};

use crate::BpStoreView;

impl BpStoreView {
    pub(super) fn spawn_mod_store_events(&mut self, cx: &mut Context<Self>) {
        let mut rx = irori_ui::backend(cx).subscribe();
        let task = cx.spawn(async move |this, cx| {
            while let Ok(ev) = rx.recv().await {
                if let Event::ModToolFinished {
                    id,
                    tool_name,
                    written_delta,
                } = ev
                {
                    let alive = this
                        .update(cx, |this, cx| {
                            if this.current_mod_game_id().as_ref() == Some(&id) {
                                if written_delta > 0 {
                                    this.with_mod_store(|ms| {
                                        ms.tool_output = Some((tool_name, written_delta));
                                    });
                                }
                                this.reload_mod_store(cx);
                                cx.notify();
                            }
                        })
                        .is_ok();
                    if !alive {
                        break;
                    }
                }
            }
        });
        self.with_mod_store(|ms| ms._events_task = Some(task));
    }

    pub(super) fn bp_check_mod_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game_id) = self.current_mod_game_id() else {
            return;
        };
        if self
            .mod_store
            .as_ref()
            .is_some_and(|ms| ms.checking_updates)
        {
            return;
        }
        self.with_mod_store(|ms| ms.checking_updates = true);
        cx.notify();
        let b = irori_ui::backend(cx);
        let gid = game_id.clone();
        let task = irori_ui::run(cx, async move { b.check_mod_updates(&gid).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.with_mod_store(|ms| ms.checking_updates = false);
                match res {
                    Ok(list) => {
                        let count = list.len();
                        if this.current_mod_game_id().as_ref() == Some(&game_id) {
                            this.with_mod_store(|ms| {
                                ms.updates =
                                    list.into_iter().map(|u| (u.mod_id.clone(), u)).collect();
                            });
                        }
                        let msg = if count == 0 {
                            t("bigpicture.mods.up_to_date")
                        } else {
                            t_args(
                                "bigpicture.mods.updates_found",
                                &[("count", &count.to_string())],
                            )
                        };
                        window.push_notification(Notification::info(msg), cx);
                    }
                    Err(e) => window.push_notification(Notification::error(format!("{e:#}")), cx),
                }
                cx.notify();
            }) {
                tracing::debug!("bp mod store closed during update check: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn bp_sort_plugins_loot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game_id) = self.current_mod_game_id() else {
            return;
        };
        if self.mod_store.as_ref().is_some_and(|ms| ms.sorting_loot) {
            return;
        }
        self.with_mod_store(|ms| ms.sorting_loot = true);
        cx.notify();
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { b.sort_plugins(&game_id).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.with_mod_store(|ms| ms.sorting_loot = false);
                match res {
                    Ok(count) => {
                        window.push_notification(
                            Notification::success(t_args(
                                "bigpicture.mods.loot_sorted",
                                &[("count", &count.to_string())],
                            )),
                            cx,
                        );
                        this.reload_mod_store(cx);
                    }
                    Err(e) => window.push_notification(Notification::error(format!("{e:#}")), cx),
                }
                cx.notify();
            }) {
                tracing::debug!("bp mod store closed during loot sort: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn bp_reset_plugins_loot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game_id) = self.current_mod_game_id() else {
            return;
        };
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { b.reset_plugin_order(&game_id).await });
        self.spawn_mod_mutation(
            "bp-loot-reset".into(),
            t("bigpicture.mods.loot_reset").to_string(),
            Some(t("bigpicture.mods.loot_reset_done")),
            task,
            window,
            cx,
        );
    }

    pub(super) fn bp_check_tool_prefix(
        &mut self,
        tool_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game_id) = self.current_mod_game_id() else {
            return;
        };
        self.with_mod_store(|ms| ms.checking_tool_id = Some(tool_id.clone()));
        cx.notify();
        let b = irori_ui::backend(cx);
        let tid = tool_id.clone();
        let task = irori_ui::run(
            cx,
            async move { b.check_mod_tool_prefix(&game_id, &tid).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.with_mod_store(|ms| {
                    ms.checking_tool_id = None;
                    if let Ok(st) = &res {
                        ms.tool_prefix_status.insert(tool_id, st.clone());
                    }
                });
                if let Err(err) = res {
                    window.push_notification(Notification::error(format!("{err:#}")), cx);
                }
                cx.notify();
            }) {
                tracing::debug!("bp mod store closed during prefix check: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn bp_install_tool_runtimes(
        &mut self,
        tool_id: String,
        verbs: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game_id) = self.current_mod_game_id() else {
            return;
        };
        self.with_mod_store(|ms| ms.checking_tool_id = Some(tool_id.clone()));
        cx.notify();
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            b.install_mod_tool_runtimes(&game_id, verbs).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.with_mod_store(|ms| ms.checking_tool_id = None);
                match res {
                    Ok(()) => {
                        window.push_notification(
                            Notification::success(t("ui.mod_tools.runtimes_installed")),
                            cx,
                        );
                        this.bp_check_tool_prefix(tool_id, window, cx);
                    }
                    Err(err) => {
                        window.push_notification(Notification::error(format!("{err:#}")), cx);
                    }
                }
                cx.notify();
            }) {
                tracing::debug!("bp mod store closed during runtime install: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn bp_run_mod_tool(
        &mut self,
        tool_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game_id) = self.current_mod_game_id() else {
            return;
        };
        let tool_name = self
            .mod_store
            .as_ref()
            .and_then(|ms| ms.mods_view.as_ref())
            .and_then(|v| v.list.tools.iter().find(|t| t.id == tool_id))
            .map(|t| t.name.clone())
            .unwrap_or_else(|| "Mod Tool".to_string());
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { b.run_mod_tool(&game_id, &tool_id).await });
        self.spawn_mod_mutation(
            "bp-tool-run".into(),
            tool_name.clone(),
            Some(t_args(
                "ui.mod_tools.launched_toast",
                &[("tool", tool_name.as_str())],
            )),
            task,
            window,
            cx,
        );
    }

    pub(super) fn bp_promote_tool_output(
        &mut self,
        tool_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game_id) = self.current_mod_game_id() else {
            return;
        };
        let b = irori_ui::backend(cx);
        let tname = tool_name.clone();
        let task = irori_ui::run(cx, async move {
            b.promote_written_to_mod(&game_id, &tname).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| match res {
                Ok(Some((_, count))) => {
                    this.with_mod_store(|ms| ms.tool_output = None);
                    window.push_notification(
                        Notification::success(t_args(
                            "ui.mod_tools.promoted_toast",
                            &[
                                ("name", &format!("{} Output", tool_name.trim())),
                                ("count", &count.to_string()),
                            ],
                        )),
                        cx,
                    );
                    this.reload_mod_store(cx);
                    cx.notify();
                }
                Ok(None) => {
                    this.with_mod_store(|ms| ms.tool_output = None);
                    window.push_notification(
                        Notification::info(t("ui.mod_tools.nothing_to_promote")),
                        cx,
                    );
                    cx.notify();
                }
                Err(err) => window.push_notification(Notification::error(format!("{err:#}")), cx),
            }) {
                tracing::debug!("bp mod store closed during promote output: {e:#}");
            }
        })
        .detach();
    }
}
