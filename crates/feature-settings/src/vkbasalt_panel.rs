//! Linux `vkBasalt` Vulkan post-processing panel: unified single-card layout
//! with built-in filters (`CAS`, `DLS`, `FXAA`, `SMAA`), X11 toggle-key picker,
//! ordered pipeline chips, virtualized `.fx` list, and collapsible shared
//! ReShade shader packs.

mod render;
mod render_fx;

use std::sync::Arc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::{
    AppContext as _, Context, Entity, SharedString, Subscription, UniformListScrollHandle, Window,
};
use irori_core::process::CancellationToken;
use irori_core::{GameId, VkBasaltSettings};
use irori_reshade::shader_packs::ShaderPackId;
use irori_services::vkbasalt::VkBasaltStatus;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use crate::form::ChoiceItem;

/// Common X11 keysyms accepted by `vkBasalt.conf` (`toggleKey`).
pub(super) const VKB_TOGGLE_KEYS: &[&str] = &[
    "Home",
    "End",
    "Insert",
    "Pause",
    "Scroll_Lock",
    "F9",
    "F10",
    "F11",
    "F12",
];

pub(crate) struct VkBasaltPanel {
    pub(super) id: GameId,
    pub(super) status: Option<VkBasaltStatus>,
    pub(super) loading: bool,
    pub(super) installing_pack: Option<ShaderPackId>,
    pub(super) search: Entity<InputState>,
    pub(super) query: String,
    pub(super) active_only: bool,
    pub(super) toggle_key_select: Entity<SelectState<Vec<ChoiceItem>>>,
    pub(super) syncing_key: bool,
    pub(super) fx_scroll: UniformListScrollHandle,
    pub(super) packs_open: bool,
    _subs: Vec<Subscription>,
}

fn toggle_key_items(current: &str) -> Vec<ChoiceItem> {
    let mut keys: Vec<String> = VKB_TOGGLE_KEYS.iter().map(|s| (*s).to_string()).collect();
    let trimmed = current.trim();
    if !trimmed.is_empty() && !keys.iter().any(|k| k == trimmed) {
        keys.insert(0, trimmed.to_string());
    }
    keys.into_iter()
        .map(|k| ChoiceItem::new(k.clone(), k))
        .collect()
}

impl VkBasaltPanel {
    pub(crate) fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("settings.postfx.vkbasalt.search_fx"))
        });
        let initial_key = {
            let k = backend(cx).settings.game(&id).vkbasalt.toggle_key;
            if k.trim().is_empty() {
                "Home".to_string()
            } else {
                k
            }
        };
        let key_items = toggle_key_items(&initial_key);
        let toggle_key_select = cx.new(|cx| {
            let mut sel = SelectState::new(key_items, None, window, cx);
            sel.set_selected_value(&SharedString::from(initial_key), window, cx);
            sel
        });
        let search_sub = cx.subscribe_in(&search, window, |this, state, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.query = state.read(cx).value().to_string();
                this.fx_scroll
                    .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
                cx.notify();
            }
        });
        let key_sub = cx.subscribe_in(
            &toggle_key_select,
            window,
            |this, _, ev: &SelectEvent<Vec<ChoiceItem>>, _, cx| {
                if this.syncing_key {
                    return;
                }
                let SelectEvent::Confirm(Some(key)) = ev else {
                    return;
                };
                let next = key.to_string();
                this.update_settings(cx, |s| s.toggle_key = next);
            },
        );
        Self {
            id,
            status: None,
            loading: false,
            installing_pack: None,
            search,
            query: String::new(),
            active_only: false,
            toggle_key_select,
            syncing_key: false,
            fx_scroll: UniformListScrollHandle::new(),
            packs_open: false,
            _subs: vec![search_sub, key_sub],
        }
    }

    pub(crate) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.status.is_none() && !self.loading {
            self.reload(window, cx);
        }
        self.sync_toggle_key_select(window, cx);
    }

    pub(crate) fn set_toggle_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = key.to_string();
        self.update_settings(cx, |s| s.toggle_key = next);
        self.sync_toggle_key_select(window, cx);
    }

    pub(super) fn sync_toggle_key_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cur = backend(cx).settings.game(&self.id).vkbasalt.toggle_key;
        let effective = if cur.trim().is_empty() {
            "Home".to_string()
        } else {
            cur
        };
        let items = toggle_key_items(&effective);
        self.syncing_key = true;
        self.toggle_key_select.update(cx, |sel, cx| {
            sel.set_items(items, window, cx);
            sel.set_selected_value(&SharedString::from(effective), window, cx);
        });
        self.syncing_key = false;
    }

    pub(super) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.loading = true;
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { Ok(b.vkbasalt_status().await) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(status) = task.await else { return };
            this.update_in(cx, |this, _, cx| {
                this.loading = false;
                this.status = Some(status);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn update_settings(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut VkBasaltSettings),
    ) {
        let b = backend(cx);
        let mut cur = b.settings.game(&self.id).vkbasalt;
        edit(&mut cur);
        b.settings
            .set_game_value(&self.id, "iroriVkBasalt", serde_json::to_value(&cur).ok());
        let gid = self.id.clone();
        let b2 = b.clone();
        b.spawn(async move {
            let _ = b2.sync_vkbasalt_config(Some(&gid), cur).await;
        });
        cx.notify();
    }

    pub(super) fn reset_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active_only = false;
        self.update_settings(cx, |s| *s = VkBasaltSettings::default());
        self.sync_toggle_key_select(window, cx);
    }

    pub(super) fn move_effect(&mut self, name: &str, delta: isize, cx: &mut Context<Self>) {
        let target = name.to_string();
        self.update_settings(cx, |s| {
            let Some(idx) = s.effects.iter().position(|e| e == &target) else {
                return;
            };
            let next = idx as isize + delta;
            if next >= 0 && (next as usize) < s.effects.len() {
                s.effects.swap(idx, next as usize);
            }
        });
    }

    pub(super) fn open_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let cur = b.settings.game(&self.id).vkbasalt;
        let gid = self.id.clone();
        let task = irori_ui::run(
            cx,
            async move { b.sync_vkbasalt_config(Some(&gid), cur).await },
        );
        cx.spawn_in(window, async move |_, cx| {
            if let Ok(path) = task.await {
                let _ = cx.update(|_, cx| cx.open_with_system(&path));
            }
        })
        .detach();
    }

    pub(super) fn install_pack(
        &mut self,
        pack: ShaderPackId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.installing_pack.is_some() {
            return;
        }
        self.installing_pack = Some(pack);
        let b = backend(cx);
        let progress: irori_core::install::ProgressSink = Arc::new(|_| {});
        let cancel = CancellationToken::new();
        let task = irori_ui::run(cx, async move {
            b.install_vkbasalt_shader_pack(pack, progress, cancel).await
        });
        let pack_name = pack.spec().name;
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            this.update_in(cx, |this, window, cx| {
                this.installing_pack = None;
                match res {
                    Ok(files) => {
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.postfx.pack.installed_notice",
                                &[("name", pack_name), ("count", &files.to_string())],
                            )),
                            cx,
                        );
                        this.reload(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.postfx.pack.install_failed")),
                            cx,
                        );
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn uninstall_pack(
        &mut self,
        pack: ShaderPackId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.installing_pack.is_some() {
            return;
        }
        self.installing_pack = Some(pack);
        let b = backend(cx);
        let task = irori_ui::run(
            cx,
            async move { b.uninstall_vkbasalt_shader_pack(pack).await },
        );
        let pack_name = pack.spec().name;
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            this.update_in(cx, |this, window, cx| {
                this.installing_pack = None;
                match res {
                    Ok(files) => {
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.postfx.pack.uninstalled_notice",
                                &[("name", pack_name), ("count", &files.to_string())],
                            )),
                            cx,
                        );
                        this.reload(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.postfx.pack.uninstall_failed")),
                            cx,
                        );
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}
