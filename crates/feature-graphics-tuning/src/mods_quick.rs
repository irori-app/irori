//! Per-game `Mods` panel under `Game Settings > Mods` (also embedded inside
//! Big Picture via `GameSettingsView::embedded`): unified Hero status card,
//! profile switcher/manager, load order with conflict & update visibility,
//! local archive install (`.zip`/`.7z`/`.rar` + drag-and-drop + FOMOD wizard),
//! Play Vanilla, and collapsed Deployment & Tools controls.

use irori_services_mods::ModsServiceExt as _;
mod actions;
mod batch;
mod fomod;
mod loot;
mod render_deploy;
mod render_hero;
mod render_list;
mod render_loader;

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, ExternalPaths, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Task, Window,
};
use irori_core::{Event, GameId};
use irori_services_mods::ModsView;
use irori_services_mods::mod_batch::ArchiveBatch;
use irori_services_mods::{StoreModSource, StoreModUpdateInfo};
use irori_ui::art::{LruImageCache, art_store};
use irori_ui::i18n::t;
use irori_ui::{backend, run};

use irori_ui::settings_widgets::{CAPSULE_RADIUS, RowState, field_row, group_panel};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ModFilter {
    All,
    Active,
    Conflicts,
}

pub(super) enum Load {
    Idle,
    Loading,
    Ready(Arc<ModsView>),
    Failed(SharedString),
}

pub struct ModsQuickPanel {
    pub(super) id: GameId,
    pub(super) embedded: bool,
    pub(super) load: Load,
    pub(super) filter: ModFilter,
    pub(super) query: String,
    pub(super) search_input: Option<Entity<InputState>>,
    pub(super) new_profile_input: Option<Entity<InputState>>,
    pub(super) show_new_profile: bool,
    pub(super) disclosure_open: bool,
    pub(super) mutating: bool,
    pub(super) installing: Option<SharedString>,
    pub(super) archive_batch: Option<ArchiveBatch>,
    pub(super) checking_updates: bool,
    pub(super) updates_checked: bool,
    pub(super) updates: HashMap<String, StoreModUpdateInfo>,
    pub(super) images: Option<Entity<LruImageCache>>,
    collections: Option<gpui_kit::AnyView>,
    config_paths: HashMap<String, std::path::PathBuf>,
    refresh: Option<Task<()>>,
    _events: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl ModsQuickPanel {
    pub(crate) fn new(id: GameId, embedded: bool) -> Self {
        Self {
            id,
            embedded,
            load: Load::Idle,
            filter: ModFilter::All,
            query: String::new(),
            search_input: None,
            new_profile_input: None,
            show_new_profile: false,
            disclosure_open: false,
            mutating: false,
            installing: None,
            archive_batch: None,
            checking_updates: false,
            updates_checked: false,
            updates: HashMap::new(),
            images: None,
            collections: None,
            config_paths: HashMap::new(),
            refresh: None,
            _events: None,
            _subscriptions: Vec::new(),
        }
    }

    pub(crate) fn set_embedded(&mut self, embedded: bool) {
        self.embedded = embedded;
    }

    pub(crate) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_initialized(window, cx);
        if matches!(self.load, Load::Idle | Load::Failed(_)) {
            self.reload(window, cx);
        }
    }

    fn ensure_initialized(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self._events.is_some() {
            return;
        }
        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("settings.mods_quick.search_placeholder"))
        });
        let search_sub = cx.subscribe_in(
            &search_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        let new_profile_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.mods_quick.profile_name_placeholder"))
        });
        let prof_sub = cx.subscribe_in(
            &new_profile_input,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.create_profile_from_input(window, cx);
                }
            },
        );
        let store = art_store(cx);
        let art_sub = cx.observe(&store, |_, _, cx| cx.notify());

        let mut rx = backend(cx).subscribe();
        let watched = self.id.clone();
        let events = cx.spawn_in(window, async move |this, cx| {
            loop {
                let needs_reload = match rx.recv().await {
                    Ok(Event::ModsChanged(changed)) if changed == watched => true,
                    Ok(Event::GameExited { id, .. }) if id == watched => true,
                    Ok(Event::Status(st)) if st.id == watched => false,
                    Ok(Event::StatusCleared(id)) if id == watched => false,
                    Ok(_) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => true,
                    Err(_) => break,
                };
                if this
                    .update_in(cx, |this, window, cx| {
                        if needs_reload {
                            this.reload(window, cx);
                        } else {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });

        self.search_input = Some(search_input);
        self.new_profile_input = Some(new_profile_input);
        self.images = Some(LruImageCache::new(32, cx));
        self._events = Some(events);
        self._subscriptions = vec![search_sub, prof_sub, art_sub];
    }

    pub(crate) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.load, Load::Ready(_)) {
            self.load = Load::Loading;
            cx.notify();
        }
        let b = backend(cx).clone();
        let id = self.id.clone();
        let extended = !self.embedded && irori_ui::hooks::has_mod_store(cx);
        self.collections = irori_ui::hooks::mod_hooks(cx)
            .collections
            .filter(|_| extended)
            .map(|make| make(id.clone(), window, cx));
        let task = run(cx, async move {
            let result = b.mods(&id).await?;
            let mut paths = HashMap::new();
            if extended && !result.list.mods.is_empty() {
                match b.list_mod_configs(&id).await {
                    Ok(files) => {
                        for f in files {
                            if let Some(name) = f.package {
                                paths.entry(name).or_insert(f.path);
                            }
                        }
                    }
                    Err(err) => tracing::debug!(?err, "mod configuration shortcuts unavailable"),
                }
            }
            Ok((result, paths))
        });
        self.refresh = Some(cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.load = match res {
                    Ok((v, paths)) => {
                        this.config_paths = paths;
                        if v.conflicts.is_empty() && this.filter == ModFilter::Conflicts {
                            this.filter = ModFilter::All;
                        }
                        Load::Ready(Arc::new(v))
                    }
                    Err(e) => Load::Failed(SharedString::from(format!("{e:#}"))),
                };
                cx.notify();
            });
        }));
    }

    /// Apply an immediate optimistic update to the rendered `ModsView`; the
    /// subsequent `Event::ModsChanged` / reload replaces it with disk truth.
    pub(super) fn edit_local(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut ModsView)) {
        if let Load::Ready(view) = &mut self.load {
            f(Arc::make_mut(view));
            cx.notify();
        }
    }

    pub(super) fn is_filtered(&self) -> bool {
        self.filter != ModFilter::All || !self.query.trim().is_empty()
    }

    #[cfg(test)]
    pub(crate) fn set_view_for_test(&mut self, view: ModsView, cx: &mut Context<Self>) {
        self.load = Load::Ready(Arc::new(view));
        cx.notify();
    }
}

pub(super) fn source_label(source: &StoreModSource) -> SharedString {
    match source {
        StoreModSource::Archive { .. } => t("settings.mods_quick.source_file"),
        StoreModSource::Thunderstore { .. } => SharedString::new_static("Thunderstore"),
        StoreModSource::Nexus { .. } => SharedString::new_static("Nexus Mods"),
        StoreModSource::GameBanana { .. } => SharedString::new_static("GameBanana"),
        StoreModSource::SteamWorkshop { .. } => SharedString::new_static("Steam Workshop"),
        StoreModSource::ToolOutput { .. } => t("settings.mods_quick.source_tool_output"),
    }
}

impl Render for ModsQuickPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_initialized(window, cx);
        let theme = cx.theme();
        let running = backend(cx).is_running(&self.id);
        let can_drop = !self.embedded && !running;

        let inner = match &self.load {
            Load::Idle | Load::Loading => group_panel(cx)
                .child(
                    h_flex()
                        .p_4()
                        .gap_2()
                        .items_center()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(Icon::new(IconName::Loader).small())
                        .child(t("settings.mods_quick.loading")),
                )
                .into_any_element(),
            Load::Failed(err) => group_panel(cx)
                .child(field_row(
                    RowState {
                        label: t("settings.mods_quick.failed"),
                        help: err.clone(),
                        ..Default::default()
                    },
                    Button::new("mq-retry")
                        .outline()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .label(t("settings.common.try_again"))
                        .on_click(cx.listener(|this, _, w, cx| this.reload(w, cx)))
                        .into_any_element(),
                    cx,
                ))
                .into_any_element(),
            Load::Ready(view) => {
                let view = view.clone();
                let hero = self.render_hero_card(&view, running, cx);
                let mods_card = (!view.list.mods.is_empty())
                    .then(|| self.render_mods_card(&view, running, window, cx));
                let loader = self.render_loader_card(&view, running, cx);
                let deployment = self.render_deployment_disclosure(&view, running, cx);
                let side = v_flex()
                    .flex_1()
                    .min_w_0()
                    .w_full()
                    .gap_3()
                    .child(self.render_profile_card(&view, running, cx))
                    .children(loader)
                    .children(self.render_conflict_review(&view, cx))
                    .children(self.collections.clone())
                    .children(deployment);
                let wide = !self.embedded
                    && irori_ui::style::visible_size(window).width >= window.rem_size() * 74.0;
                let body = if let Some(list) = mods_card {
                    if wide {
                        h_flex()
                            .w_full()
                            .gap_3()
                            .items_start()
                            .child(
                                v_flex()
                                    .w(gpui_kit::relative(0.56))
                                    .flex_shrink_0()
                                    .min_w_0()
                                    .child(list),
                            )
                            .child(side)
                    } else {
                        v_flex()
                            .w_full()
                            .gap_3()
                            .child(list)
                            .child(side.flex_none())
                    }
                } else {
                    side.flex_none()
                };
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(hero)
                    .child(body)
                    .into_any_element()
            }
        };

        let mut root = v_flex().w_full();
        if let Some(images) = &self.images {
            root = root.image_cache(images.clone());
        }
        root.id("mods-quick-root")
            .when(can_drop, |d| {
                d.on_drop(cx.listener(Self::on_paths_dropped))
                    .drag_over::<ExternalPaths>(|style, _, _, cx| {
                        style
                            .bg(cx.theme().drop_target)
                            .rounded(cx.theme().radius_lg)
                    })
            })
            .child(inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_label_maps_all_providers() {
        assert_eq!(
            source_label(&StoreModSource::Nexus {
                domain: "skyrimspecialedition".into(),
                mod_id: 1,
                file_id: 2,
            }),
            "Nexus Mods"
        );
        assert_eq!(
            source_label(&StoreModSource::Thunderstore {
                community: "valheim".into(),
                namespace: "denikson".into(),
                name: "BepInExPack".into(),
            }),
            "Thunderstore"
        );
        assert_eq!(
            source_label(&StoreModSource::GameBanana {
                game_id: 1,
                mod_id: 2,
                file_id: 3,
            }),
            "GameBanana"
        );
        assert_eq!(
            source_label(&StoreModSource::SteamWorkshop {
                app_id: 489830,
                published_file_id: 99,
            }),
            "Steam Workshop"
        );
        assert!(
            !source_label(&StoreModSource::Archive {
                file_name: "patch.zip".into(),
            })
            .is_empty()
        );
    }
}
