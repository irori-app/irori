//! A listing is static. A review owns the exact archive, never a mutable
//! extraction directory, a network URL or an authority supplied by the feed.
use super::runtime::{
    TrialApproval, ensure_runtime, fetch_bounded_bytes, now_unix_secs, open_trust_store,
};
use crate::consent_modal::{ConsentMode, open_consent_modal};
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

pub(crate) fn is_update(installed: &str, offered: &str) -> bool {
    match (
        semver::Version::parse(installed),
        semver::Version::parse(offered),
    ) {
        (Ok(old), Ok(new)) => new.cmp_precedence(&old).is_gt(),
        _ => false,
    }
}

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
    let report = review.report.clone();
    let choice = std::cell::RefCell::new(Some((review, pending)));
    open_consent_modal(
        report,
        mode,
        Rc::new(move |window, cx| {
            let Some((review, pending)) = choice.take() else {
                return;
            };
            let b = irori_ui::backend(cx);
            let port = irori_ui::store_ports::extensions_port(cx);
            let task = irori_ui::run(cx, async move {
                let _pending = pending;
                ensure!(!b.ext_host.is_suppressed(), "safe mode");
                let consent = ops::consent_store(&b);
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
                    ops::approve_and_install_extension(checked.candidate, b.clone(), port).await;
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
    let Some(b) = super::runtime::try_backend_handle(cx) else {
        return;
    };
    if b.ext_host.is_suppressed() {
        notify_warning(t("settings.addons.safe_mode.banner"), window, cx);
        return;
    }
    if irori_core::net::working_offline() {
        notify_warning(t("manage.addons.catalog.status_offline"), window, cx);
        return;
    }
    let Some(pending) = Pending::acquire() else {
        notify_info(t("game.install.blocker.working"), window, cx);
        return;
    };
    notify_info(t("manage.updates.irori_downloading"), window, cx);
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
                Review::prepare(approval, bytes, &consent, &state, now_unix_secs())
            })
            .await
            .context("extension inspection task")??;
        Ok((review, pending))
    });
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            if let Err(e) = cx.update(|w, cx| match result {
                Ok((review, pending)) => confirm(review, pending, w, cx),
                Err(e) => notify_error(t("settings.addons.toast.install_failed"), &e, w, cx),
            }) {
                tracing::debug!("window closed before extension consent: {e}");
            }
        })
        .detach();
}

#[cfg(test)]
#[path = "extension_tests.rs"]
mod tests;
