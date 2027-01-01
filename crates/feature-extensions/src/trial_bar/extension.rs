//! A listing is static. A review owns the exact archive, never a mutable
//! extraction directory, a network URL or an authority supplied by the feed.
use super::runtime::{
    TrialApproval, ensure_runtime, fetch_bounded_bytes, now_unix_secs, open_trust_store,
};
use crate::consent_modal::{ConsentMode, open_review_modal};
use crate::ops;
use anyhow::{Context as _, Result, ensure};
use gpui_kit::{App, Window};
use irori_extensions::{
    ConsentStore, ExtensionConsentReport, ExtensionGrant, StagedExtensionCandidate,
    inventory::inspect_catalog_archive,
};
use irori_packs::{AddonKind, CatalogPackEntry, RootPayload, VerifiedCatalog};
use irori_ui::i18n::{t, t_args};
use irori_ui::toast::{notify_error, notify_info, notify_success, notify_warning};
use std::{
    path::Path,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

// A stored ZIP can be slightly larger than the extracted package.
const MAX_DOWNLOAD: usize =
    irori_extensions::dx::MAX_EXT_ARCHIVE_UNPACKED_BYTES as usize + 128 * 1024;
static ACTIVE: AtomicBool = AtomicBool::new(false);

struct Pending;
impl Pending {
    fn acquire() -> Option<Self> {
        ACTIVE
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self)
    }
}
impl Drop for Pending {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::Release);
    }
}

struct Review {
    approval: TrialApproval,
    bytes: Vec<u8>,
    report: ExtensionConsentReport,
    previous: Option<ExtensionGrant>,
}

fn limit(entry: &CatalogPackEntry) -> Result<usize> {
    ensure!(
        entry.kind == AddonKind::Extension,
        "expected a functional extension"
    );
    let size = usize::try_from(entry.size_bytes)?;
    ensure!(size <= MAX_DOWNLOAD, "extension archive too large");
    Ok(if size == 0 { MAX_DOWNLOAD } else { size })
}

use crate::model::is_update;

struct Checked {
    candidate: StagedExtensionCandidate,
    previous: Option<ExtensionGrant>,
    // Cleanup belongs to the worker even when validation or installation fails.
    dir: tempfile::TempDir,
}

fn inspect(
    approval: &TrialApproval,
    bytes: &[u8],
    consent: &ConsentStore,
    state: &Path,
    now: i64,
) -> Result<Checked> {
    let e = &approval.entry;
    let cap = limit(e)?;
    ensure!(
        !bytes.is_empty() && bytes.len() <= cap && (e.size_bytes == 0 || bytes.len() == cap),
        "extension size mismatch"
    );
    let trust = open_trust_store(state, approval.root.clone())?;
    trust.verify_package_download(&approval.catalog, e, bytes, now)?;
    let previous = consent.read_grant(&e.id)?;
    if let Some(old) = previous.as_ref() {
        ensure!(
            is_update(&old.version, &e.version),
            "catalog version must be newer than the installed version"
        );
    }
    ensure!(
        consent.pending_upgrade_report(&e.id)?.is_none(),
        "review the pending update first"
    );
    let (candidate, tmp) = inspect_catalog_archive(bytes, consent)?;
    ensure!(
        candidate.report.ext_id == e.id && candidate.report.version == e.version,
        "catalog identity does not match extension"
    );
    ensure!(
        e.permissions
            .as_deref()
            .is_none_or(|declared| declared == &candidate.report.permissions),
        "signed permissions do not match the extension manifest"
    );
    ensure!(
        consent.read_grant(&e.id)? == previous,
        "extension changed while checking package"
    );
    Ok(Checked {
        candidate,
        previous,
        dir: tmp,
    })
}

impl Review {
    fn prepare(
        approval: TrialApproval,
        bytes: Vec<u8>,
        consent: &ConsentStore,
        state: &Path,
        now: i64,
    ) -> Result<Self> {
        let checked = inspect(&approval, &bytes, consent, state, now)?;
        Ok(Self {
            approval,
            bytes,
            report: checked.candidate.report,
            previous: checked.previous,
        })
    }

    fn run_fixture(&self, consent: &ConsentStore, state: &Path, now: i64) -> Result<String> {
        // Never use an installed directory or the user's live runtime here.
        let checked = inspect(&self.approval, &self.bytes, consent, state, now)?;
        crate::view::workshop::preview(&checked.candidate.staging_dir)
    }

    fn reopen(self, consent: &ConsentStore, state: &Path, now: i64) -> Result<Checked> {
        let checked = inspect(&self.approval, &self.bytes, consent, state, now)?;
        ensure!(
            checked.previous == self.previous && checked.candidate.report == self.report,
            "review no longer matches current permissions"
        );
        Ok(checked)
    }
}

fn confirm(review: Review, pending: Pending, window: &mut Window, cx: &mut App) {
    let mode = if review.previous.is_some() {
        ConsentMode::Upgrade
    } else {
        ConsentMode::Install
    };
    let local = review
        .previous
        .as_ref()
        .is_some_and(|g| g.catalog_zip_sha256.is_none());
    let report = review.report.clone();
    let choice = std::cell::RefCell::new(Some((review, pending)));
    open_review_modal(
        report,
        mode,
        local,
        Rc::new(move |window, cx| {
            let Some((review, pending)) = choice.take() else {
                return;
            };
            let b = irori_ui::backend(cx);
            let port = irori_ui::store_ports::extensions_port(cx);
            let task = irori_ui::run(cx, async move {
                let _pending = pending;
                let _edit = b.ext_host.dev_edit().await;
                ensure!(!b.ext_host.is_suppressed(), "safe mode");
                let consent = ops::consent_store(&b);
                let archive_hash = review.approval.entry.sha256.clone();
                let checked = b
                    .spawn_blocking(move || {
                        review.reopen(
                            &consent,
                            &irori_core::Paths::get().state_dir(),
                            now_unix_secs(),
                        )
                    })
                    .await
                    .context("extension review task")??;
                ensure!(!b.ext_host.is_suppressed(), "safe mode");
                let result =
                    ops::install_candidate(checked.candidate, b.clone(), port, Some(archive_hash))
                        .await;
                if let Err(e) = b
                    .spawn_blocking(move || checked.dir.close())
                    .await
                    .context("extension cleanup task")
                    .and_then(|result| result.map_err(anyhow::Error::from))
                {
                    tracing::warn!("could not remove temporary extension files: {e}");
                }
                result
            });
            window
                .spawn(cx, async move |cx| {
                    let result = task.await;
                    if let Err(e) = cx.update(|w, cx| match result {
                        Ok(grant) => {
                            crate::view::notify_addons_changed(cx);
                            notify_success(
                                t_args(
                                    "settings.addons.toast.ext_installed",
                                    &[("id", &grant.ext_id)],
                                ),
                                w,
                                cx,
                            );
                        }
                        Err(e) => {
                            notify_error(t("settings.addons.toast.install_failed"), &e, w, cx)
                        }
                    }) {
                        tracing::debug!("window closed after extension consent: {e}");
                    }
                })
                .detach();
        }),
        None,
        window,
        cx,
    );
}

/// Download only after the user asks to review the signed release. No worker
/// host, grant write or installed directory is involved until consent.
pub(crate) fn request(
    catalog: Arc<VerifiedCatalog>,
    entry: CatalogPackEntry,
    root: Option<RootPayload>,
    window: &mut Window,
    cx: &mut App,
) {
    load(catalog, entry, root, false, window, cx);
}

pub(crate) fn preview(
    catalog: Arc<VerifiedCatalog>,
    entry: CatalogPackEntry,
    root: Option<RootPayload>,
    window: &mut Window,
    cx: &mut App,
) {
    load(catalog, entry, root, true, window, cx);
}

fn load(
    catalog: Arc<VerifiedCatalog>,
    entry: CatalogPackEntry,
    root: Option<RootPayload>,
    test: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(b) = super::runtime::try_backend_handle(cx) else {
        return;
    };
    if b.ext_host.is_suppressed() {
        notify_warning(t("settings.addons.safe_mode.banner"), window, cx);
        return;
    }
    if crate::trial_bar::catalog_offline() {
        notify_warning(t("manage.addons.catalog.status_offline"), window, cx);
        return;
    }
    let Some(pending) = Pending::acquire() else {
        notify_info(t("game.install.blocker.working"), window, cx);
        return;
    };
    if !irori_packs::catalog::rehearsal_enabled() {
        notify_info(t("addons.label.downloading_status"), window, cx);
    }
    let root = root.or_else(|| ensure_runtime(cx).trust_root.clone());
    let task = irori_ui::run(cx, async move {
        let approval = TrialApproval {
            catalog,
            entry,
            root,
        };
        let state = irori_core::Paths::get().state_dir();
        let cap = limit(&approval.entry)?;
        approval.check(&state)?;
        let bytes = fetch_bounded_bytes(&approval.entry.download_url, cap, true).await?;
        let consent = ops::consent_store(&b);
        let review = b
            .spawn_blocking(move || {
                let review = Review::prepare(approval, bytes, &consent, &state, now_unix_secs())?;
                let result = test
                    .then(|| review.run_fixture(&consent, &state, now_unix_secs()))
                    .transpose()?;
                Ok::<_, anyhow::Error>((review, result))
            })
            .await
            .context("extension inspection task")??;
        Ok((review, pending))
    });
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            if let Err(e) = cx.update(|w, cx| match result {
                Ok(((review, None), pending)) => confirm(review, pending, w, cx),
                Ok(((review, Some(output)), pending)) => show_test(review, pending, output, w, cx),
                Err(e) => notify_error(t("settings.addons.toast.install_failed"), &e, w, cx),
            }) {
                tracing::debug!("window closed before extension consent: {e}");
            }
        })
        .detach();
}

/// Keep just one verified archive while its preview is open. Closing the
/// modal drops it. Continuing reuses the exact ZIP and checks it once more.
fn show_test(review: Review, pending: Pending, output: String, window: &mut Window, cx: &mut App) {
    use gpui_kit::component::{WindowExt as _, v_flex};
    use gpui_kit::{IntoElement as _, ParentElement as _, Styled as _, div};
    use irori_ui::components::{
        CapsuleBtn, CapsuleBtnExt as _, ModalShellSpec, modal_footer, open_modal_shell,
    };
    let title = format!("{} · {}", review.report.name, review.report.version).into();
    let entry = &review.approval.entry;
    let caption: gpui_kit::SharedString = irori_packs::resolve_localized(
        &entry.description,
        &entry.l10n,
        &irori_ui::i18n::language(),
        |l| l.description.as_deref(),
    )
    .to_owned()
    .into();
    let display: gpui_kit::SharedString = output.into();
    let choice = Rc::new(std::cell::RefCell::new(Some((review, pending))));
    open_modal_shell(
        ModalShellSpec {
            title,
            width_rems: 38.,
            scroll: Some(("catalog-test-results".into(), 25.)),
            ..Default::default()
        },
        Rc::new(move |_, cx| {
            let colors = irori_ui::theme::UiColors::of(cx);
            v_flex()
                .gap_3()
                .w_full()
                .child(div().text_sm().whitespace_normal().child(caption.clone()))
                .child(
                    div()
                        .bg(colors.muted_bg)
                        .rounded_lg()
                        .p_3()
                        .text_sm()
                        .whitespace_normal()
                        .child(display.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted)
                        .whitespace_normal()
                        .child(t("manage.addons.catalog.test_fixture")),
                )
                .into_any_element()
        }),
        Some(Rc::new(move |_, cx| {
            let choice = Rc::clone(&choice);
            let close = CapsuleBtn::ghost("catalog-test-close", t("settings.addons.action.close"))
                .on_press(|_, w, cx| w.close_dialog(cx));
            let install = CapsuleBtn::primary(
                "catalog-test-review",
                t("manage.addons.catalog.preview_review_extension"),
            )
            .on_press(move |_, w, cx| {
                if let Some((review, pending)) = choice.take() {
                    w.close_dialog(cx);
                    w.defer(cx, move |w, cx| confirm(review, pending, w, cx));
                }
            });
            modal_footer(
                None,
                vec![close.into_any_element(), install.into_any_element()],
                cx,
            )
        })),
        window,
        cx,
    );
}

/// Passive diagnostic for an isolated rehearsal build. Use the same refresh,
/// rotation, resolution and review paths as the UI. Never approve or run JS.
pub async fn verify_rehearsal_catalog() -> Result<String> {
    use super::{CatalogRefreshOutcome, fetch_and_verify_catalog};
    ensure!(
        irori_packs::catalog::rehearsal_enabled(),
        "not a rehearsal build"
    );
    let paths = irori_core::Paths::get();
    let state = paths.state_dir();
    let service = irori_packs::PacksService::for_paths(paths);
    let store = ConsentStore::new(irori_extensions::ExtensionStorageLayout::from_paths(paths));
    let catalog =
        match fetch_and_verify_catalog(irori_packs::CATALOG_BASE_URL, &state, None, &service, None)
            .await
        {
            CatalogRefreshOutcome::Verified(v, _, _) => v,
            CatalogRefreshOutcome::FetchError(message) => anyhow::bail!(message),
            CatalogRefreshOutcome::CatalogError(error) => return Err(error.into()),
        };
    let mut offers = std::collections::BTreeMap::new();
    for entry in &catalog.payload.packs {
        if entry.kind != AddonKind::Extension {
            continue;
        }
        let bytes = fetch_bounded_bytes(&entry.download_url, limit(entry)?, true).await?;
        let approval = TrialApproval {
            catalog: Arc::clone(&catalog),
            entry: entry.clone(),
            root: None,
        };
        let checked = inspect(&approval, &bytes, &store, &state, now_unix_secs())?;
        offers.insert(entry.id.as_str(), checked.candidate.report.version.clone());
    }
    Ok(serde_json::to_string(&serde_json::json!({
        "seq": catalog.payload.seq,
        "offers": offers,
        "key": catalog.payload.key_id,
        "revocations": catalog.payload.revoked.len(),
    }))?)
}

#[cfg(test)]
#[path = "extension_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "extension_pilot_tests.rs"]
mod pilot;
