//! Deep-link (`irori://addon/<id>`) preview modal and `--ext-dev <dir>`
//! developer hot-load ephemeral consent modal.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, Window, div};
use irori_ui::backend;
use irori_ui::components::{
    CAPSULE_RADIUS, ModalShellSpec, Pill, PillTone, close_modal_button, modal_footer,
    open_modal_shell, status_banner,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::extensions_port;
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;
use irori_ui::toast::{notify_error, notify_success, notify_warning};

use crate::consent_modal::{ConsentMode, open_consent_modal, open_permissions_modal};
use crate::model::is_safe_addon_id;
use crate::ops;

/// Handle a validated `irori://addon/<id>` deep link by inspecting installed
/// state off the UI thread and opening either its permissions view or an addon
/// preview/install dialog.
pub fn open_addon_modal(addon_id: String, window: &mut Window, cx: &mut App) {
    open_local(addon_id, true, window, cx);
}

pub(crate) fn open_details(addon_id: String, window: &mut Window, cx: &mut App) {
    open_local(addon_id, false, window, cx);
}

fn open_local(addon_id: String, access: bool, window: &mut Window, cx: &mut App) {
    if !is_safe_addon_id(&addon_id) {
        notify_warning(t("settings.addons.deep_link.invalid_id"), window, cx);
        return;
    }
    let b = backend(cx);
    let task = irori_ui::run(cx, async move {
        let mut snapshot = ops::load_snapshot(b.clone()).await;
        let (cached, changed) = if access || snapshot.suppressed {
            (None, false)
        } else {
            catalog_for_link(&b).await?
        };
        if changed {
            snapshot = ops::load_snapshot(b).await;
        }
        Ok((snapshot, cached, changed))
    });
    window
        .spawn(cx, async move |cx| {
            let Ok((snap, cached, changed)) = task.await else {
                return;
            };
            let update_res = cx.update(|window, cx| {
                if changed {
                    crate::view::notify_addons_changed(cx);
                }
                if let Some(index) = cached.as_ref() {
                    crate::trial_bar::set_cached_verified_catalog(index.clone(), None, cx);
                }
                if !access
                    && !snap.suppressed
                    && let Some(catalog) =
                        cached.or_else(|| crate::trial_bar::cached_verified_catalog(cx))
                    && let Some(item) = catalog.payload.find_pack(&addon_id)
                    && item.kind == irori_packs::AddonKind::Extension
                    && snap.find_pack(&addon_id).is_none()
                {
                    use crate::state::catalog_state::Release;
                    let installed = snap.find_extension(&addon_id);
                    if installed.is_none_or(|old| {
                        crate::model::is_update(&old.manifest.version, &item.version)
                    }) {
                        let release = if installed.is_some() {
                            Release::Newer(0)
                        } else {
                            Release::Absent
                        };
                        crate::catalog::details::open_listing(
                            addon_id,
                            Some(catalog),
                            None,
                            release,
                            window,
                            cx,
                        );
                        return;
                    }
                }
                if let Some(ext) = snap.find_extension(&addon_id).cloned() {
                    if access {
                        open_permissions_modal(
                            ext,
                            Rc::new(|_, cx| crate::view::notify_addons_changed(cx)),
                            window,
                            cx,
                        );
                    } else {
                        crate::catalog::details::extension(ext, window, cx);
                    }
                    return;
                }
                if let Some(pack) = snap.find_pack(&addon_id) {
                    crate::catalog::details::pack(pack, window, cx);
                } else if crate::trial_bar::cached_verified_catalog(cx)
                    .is_some_and(|cat| cat.payload.find_pack(&addon_id).is_some())
                {
                    crate::catalog::open_addon_preview(addon_id, window, cx);
                } else {
                    open_addon_preview_dialog(addon_id, window, cx);
                }
            });
            if let Err(e) = update_res {
                tracing::debug!("window closed before addon deep-link modal opened: {e:#}");
            }
        })
        .detach();
}

/// A cold deep link can resolve a listing without fetching a ZIP. Reuse
/// the signed disk snapshot and the same rotation path as the browser.
pub(crate) async fn catalog_for_link(
    backend: &irori_services::Backend,
) -> anyhow::Result<(Option<std::sync::Arc<irori_packs::VerifiedCatalog>>, bool)> {
    use crate::trial_bar::{
        CatalogRefreshOutcome, catalog_offline, fetch_and_verify_catalog, now_unix_secs,
        open_trust_store,
    };
    let cached = backend
        .spawn_blocking(|| {
            let state = irori_core::Paths::get().state_dir();
            open_trust_store(&state, None)
                .and_then(|trust| trust.cached_catalog(now_unix_secs()))
                .ok()
                .flatten()
                .filter(|(_, stale)| !stale)
                .map(|(index, _)| std::sync::Arc::new(index))
        })
        .await?;
    if cached.is_some() || catalog_offline() || !backend.running_games().is_empty() {
        return Ok((cached, false));
    }
    let state = irori_core::Paths::get().state_dir();
    let outcome = fetch_and_verify_catalog(
        irori_packs::CATALOG_BASE_URL,
        &state,
        None,
        &backend.packs,
        Some(ops::consent_store(backend)),
    )
    .await;
    if let CatalogRefreshOutcome::Verified(index, _, items) = outcome {
        let changed = ops::enforce_revocations(backend, &items, &index.payload.revoked).await?;
        return Ok((Some(index), changed));
    }
    Ok((None, false))
}

fn open_addon_preview_dialog(addon_id: String, window: &mut Window, cx: &mut App) {
    let title = t_args("settings.addons.deep_link.title", &[("id", &addon_id)]);
    let catalog_url = format!("https://addons.irori.app/addon/{addon_id}");
    let body_id = addon_id.clone();

    open_modal_shell(
        ModalShellSpec {
            title,
            icon: Some((IconName::Puzzle, PillTone::Primary)),
            width_rems: 34.0,
            scroll: None,
            on_close: None,
        },
        Rc::new(move |_, cx| {
            let c = UiColors::of(cx);
            let mono = cx.theme().mono_font_family.clone();
            let mut col = v_flex().w_full().gap_3().child(
                surface_box(cx)
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .font_family(mono)
                                    .min_w_0()
                                    .truncate()
                                    .child(body_id.clone()),
                            )
                            .child(Pill::tonal(
                                t("settings.addons.deep_link.external_badge"),
                                PillTone::Info,
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .child(t("settings.addons.deep_link.review_hint")),
                    ),
            );
            col = col.child(status_banner(
                "addon-deep-link-safety".into(),
                IconName::ShieldCheck,
                PillTone::Info,
                t("settings.addons.deep_link.safety_note"),
                None,
                cx,
            ));
            col.into_any_element()
        }),
        Some(Rc::new(move |_, cx| {
            let url = catalog_url.clone();
            let mut actions: Vec<AnyElement> = vec![close_modal_button(
                "addon-deep-link-close",
                t("settings.addons.action.close"),
            )];
            actions.push(
                Button::new("addon-deep-link-open-hub")
                    .primary()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::ExternalLink)
                    .label(t("settings.addons.deep_link.open_hub"))
                    .on_click(move |_, window, cx| {
                        if let Some(valid) = irori_ui::web_url(&url) {
                            cx.open_url(&valid);
                        }
                        window.close_dialog(cx);
                    })
                    .into_any_element(),
            );
            modal_footer(None, actions, cx)
        })),
        window,
        cx,
    );
}

/// Handle `--ext-dev <dir>` by validating the folder off the UI thread and
/// presenting an ephemeral session consent dialog (never writing `grants.json`).
pub fn open_ext_dev_modal(dir: PathBuf, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    if b.boot_guard.is_suppressed() || b.ext_host.is_suppressed() {
        notify_warning(t("settings.addons.safe_mode.dev_blocked"), window, cx);
        return;
    }
    let inspect_dir = dir.clone();
    let task = irori_ui::run(cx, ops::inspect_dev_extension(inspect_dir, b));
    window
        .spawn(cx, async move |cx| {
            let res = task.await;
            let update_res = cx.update(|window, cx| match res {
                Ok(report) => {
                    let approve_dir = dir.clone();
                    let expected_report = report.clone();
                    open_consent_modal(
                        report,
                        ConsentMode::DevSession,
                        Rc::new(move |window, cx| {
                            let b = backend(cx);
                            let port = extensions_port(cx);
                            let load_dir = approve_dir.clone();
                            let expected = expected_report.clone();
                            let task = irori_ui::run(
                                cx,
                                ops::approve_dev_extension(load_dir, expected, b, port),
                            );
                            window
                                .spawn(cx, async move |cx| {
                                    let res = task.await;
                                    let done = cx.update(|window, cx| match res {
                                        Ok(rep) => {
                                            crate::dev_watch::extension(
                                                rep.ext_id.clone(),
                                                window,
                                                cx,
                                            );
                                            crate::view::notify_addons_changed(cx);
                                            notify_success(
                                                t_args(
                                                    "settings.addons.toast.dev_loaded",
                                                    &[("name", &rep.name)],
                                                ),
                                                window,
                                                cx,
                                            );
                                        }
                                        Err(e) => notify_error(
                                            t("settings.addons.toast.dev_load_failed"),
                                            &e,
                                            window,
                                            cx,
                                        ),
                                    });
                                    if let Err(e) = done {
                                        tracing::debug!(
                                            "window closed during --ext-dev load: {e:#}"
                                        );
                                    }
                                })
                                .detach();
                        }),
                        None,
                        window,
                        cx,
                    );
                }
                Err(e) => {
                    notify_error(
                        t("settings.addons.toast.dev_inspect_failed"),
                        &e,
                        window,
                        cx,
                    );
                }
            });
            if let Err(e) = update_res {
                tracing::debug!("window closed before --ext-dev modal opened: {e:#}");
            }
        })
        .detach();
}
