//! Overflow menu and mutation actions for rows in the emulator `Catalog` tab.

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{Context, WeakEntity, Window};
use irori_engines::{Host, ReleaseChannel};
use irori_services::EngineStatus;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use super::super::EmulatorsView;
use super::super::configure::open_engine_settings;
use super::super::custom::{
    confirm_remove_custom_engine, custom_definition, open_custom_engine_dialog,
};
use super::super::source_dialog::{SourceTab, open_add_source_dialog};
use super::super::ui::channel_label;
use super::super::versions_dialog::open_versions_dialog;
use crate::common::{notify_error, notify_success};

fn log_closed<T>(res: anyhow::Result<T>) {
    if let Err(err) = res {
        tracing::debug!("emulators catalog view closed before action completed: {err:#}");
    }
}

impl EmulatorsView {
    pub(super) fn rollback_engine(
        &mut self,
        id: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let id_run = id.clone();
        let task = irori_ui::run(cx, async move { b.rollback_engine(&id_run).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            log_closed(this.update_in(cx, |this, window, cx| {
                match res {
                    Ok(Some(ver)) => notify_success(
                        t_args(
                            "manage.emulators.catalog.rolled_back",
                            &[("engine", &name), ("version", &ver)],
                        ),
                        window,
                        cx,
                    ),
                    Ok(None) => {}
                    Err(e) => notify_error(
                        t_args(
                            "manage.emulators.catalog.rollback_failed",
                            &[("engine", &name)],
                        ),
                        &e,
                        window,
                        cx,
                    ),
                }
                this.load(window, cx);
            }));
        })
        .detach();
    }

    pub(super) fn set_channel(
        &mut self,
        id: String,
        channel: ReleaseChannel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let task = irori_ui::run(
            cx,
            async move { b.set_engine_channel(&id, Some(channel)).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            log_closed(this.update_in(cx, |this, window, cx| {
                if let Err(e) = res {
                    notify_error(t("manage.emulators.catalog.channel_failed"), &e, window, cx);
                }
                this.load(window, cx);
                this.load_releases(window, cx);
            }));
        })
        .detach();
    }

    pub(super) fn toggle_track_only(
        &mut self,
        id: String,
        next: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let task = irori_ui::run(
            cx,
            async move { b.set_engine_track_only(&id, Some(next)).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            log_closed(this.update_in(cx, |this, window, cx| {
                if let Err(e) = res {
                    notify_error(t("manage.emulators.catalog.channel_failed"), &e, window, cx);
                }
                this.load(window, cx);
            }));
        })
        .detach();
    }

    pub(super) fn detach_portable(
        &mut self,
        id: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.detach_external_portable(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            log_closed(this.update_in(cx, |this, window, cx| {
                match res {
                    Ok(()) => notify_success(
                        t_args(
                            "manage.emulators.catalog.detached_notice",
                            &[("engine", &name)],
                        ),
                        window,
                        cx,
                    ),
                    Err(e) => {
                        notify_error(t("manage.emulators.catalog.detach_failed"), &e, window, cx)
                    }
                }
                this.load(window, cx);
            }));
        })
        .detach();
    }
}

pub(super) fn build_catalog_row_menu(
    mut menu: PopupMenu,
    st: &EngineStatus,
    view: &WeakEntity<EmulatorsView>,
    host: Host,
) -> PopupMenu {
    let m = &st.manifest;
    if let Some(prev) = st.rollback_version.clone() {
        let (v, id, name) = (view.clone(), m.id.clone(), m.name.clone());
        menu = menu.item(
            PopupMenuItem::new(t_args(
                "manage.emulators.catalog.rollback_to",
                &[("version", &prev)],
            ))
            .icon(IconName::RotateCcw)
            .on_click(move |_, w, cx| {
                log_closed(v.update(cx, |this, cx| {
                    this.rollback_engine(id.clone(), name.clone(), w, cx);
                }));
            }),
        );
    }

    if m.downloadable_on(host) || st.newest_managed().is_some() {
        let id = m.id.clone();
        menu = menu.item(
            PopupMenuItem::new(t("manage.emulators.catalog.versions"))
                .icon(IconName::Layers)
                .on_click(move |_, w, cx| open_versions_dialog(id.clone(), w, cx)),
        );
    }

    if st.data_home.exists() {
        let dir = st.data_home.clone();
        menu = menu.item(
            PopupMenuItem::new(t("manage.emulators.catalog.data_folder"))
                .icon(IconName::FolderOpen)
                .on_click(move |_, _, cx| cx.reveal_path(&dir)),
        );
    }

    if m.downloadable_on(host) {
        menu = menu.separator();
        for ch in [
            ReleaseChannel::Stable,
            ReleaseChannel::Prerelease,
            ReleaseChannel::Rolling,
        ] {
            let (v, id) = (view.clone(), m.id.clone());
            let active = st.effective_channel == ch;
            menu = menu.item(
                PopupMenuItem::new(format!(
                    "{}: {}",
                    t("manage.emulators.catalog.channel"),
                    channel_label(ch)
                ))
                .checked(active)
                .on_click(move |_, w, cx| {
                    log_closed(v.update(cx, |this, cx| this.set_channel(id.clone(), ch, w, cx)));
                }),
            );
        }
        let (v, id, next_track) = (view.clone(), m.id.clone(), !st.effective_track_only);
        menu = menu.item(
            PopupMenuItem::new(t("manage.emulators.catalog.tag.track_only"))
                .checked(st.effective_track_only)
                .on_click(move |_, w, cx| {
                    log_closed(v.update(cx, |this, cx| {
                        this.toggle_track_only(id.clone(), next_track, w, cx);
                    }));
                }),
        );
    }

    menu = menu.separator();
    if st.external_portable.is_some() {
        let (v, id, name) = (view.clone(), m.id.clone(), m.name.clone());
        menu = menu.item(
            PopupMenuItem::new(t("manage.emulators.catalog.detach_portable"))
                .icon(IconName::Unlink)
                .on_click(move |_, w, cx| {
                    log_closed(v.update(cx, |this, cx| {
                        this.detach_portable(id.clone(), name.clone(), w, cx);
                    }));
                }),
        );
    } else {
        let id = m.id.clone();
        menu = menu.item(
            PopupMenuItem::new(t("manage.emulators.catalog.adopt_portable"))
                .icon(IconName::FolderPlus)
                .on_click(move |_, w, cx| {
                    open_add_source_dialog(SourceTab::Portable, Some(id.clone()), w, cx);
                }),
        );
    }

    if !m.options.is_empty() {
        let id = m.id.clone();
        menu = menu.item(
            PopupMenuItem::new(t("manage.emulators.configure"))
                .icon(IconName::Settings)
                .on_click(move |_, w, cx| open_engine_settings(&id, w, cx)),
        );
    }

    if m.custom {
        let (ex, id, name) = (custom_definition(st), m.id.clone(), m.name.clone());
        menu = menu
            .item(
                PopupMenuItem::new(t("manage.emulators.custom.edit"))
                    .icon(IconName::Wrench)
                    .on_click(move |_, w, cx| open_custom_engine_dialog(Some(ex.clone()), w, cx)),
            )
            .item(
                PopupMenuItem::new(t("manage.emulators.custom.remove"))
                    .icon(IconName::Trash)
                    .on_click(move |_, w, cx| {
                        confirm_remove_custom_engine(id.clone(), name.clone(), w, cx);
                    }),
            );
    }

    if !m.homepage.is_empty() {
        let url = m.homepage.clone();
        menu = menu.item(
            PopupMenuItem::new(t("manage.emulators.homepage"))
                .icon(IconName::ExternalLink)
                .on_click(move |_, _, cx| cx.open_url(&url)),
        );
    }
    menu
}
