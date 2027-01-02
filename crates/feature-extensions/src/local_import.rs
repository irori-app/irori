//! Local review shared by Addons and Appearance. Only Addons supplies the
//! extension consent callback. Closing the dialog drops the candidate bytes.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use gpui_kit::{App, Window, assets::IconName};
use irori_packs::local::{LocalReview, ReviewedPack, review_local_source};
use irori_ui::components::{ConfirmModalSpec, open_confirm_modal};
use irori_ui::i18n::{language, t, t_args};
use irori_ui::toast::notify_warning;

use crate::state::manager_state::{LocalPackImportOutcome, needs_fixes_outcome};

type ExtensionAction = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;
type PackAction = Rc<dyn Fn(Result<LocalPackImportOutcome>, &mut Window, &mut App)>;

pub(crate) fn review_source(path: PathBuf, cx: &App) -> irori_ui::BackendTask<Result<LocalReview>> {
    let backend = irori_ui::backend(cx);
    let service = backend.packs.clone();
    irori_ui::run(cx, async move {
        backend
            .spawn_blocking(move || {
                let review = review_local_source(&path)?;
                if let LocalReview::Pack(pack) = &review {
                    pack.ensure_available(&service)?;
                }
                Ok(review)
            })
            .await
            .context("inspect local addon")?
    })
}

pub(crate) fn start(
    path: PathBuf,
    extension: Option<ExtensionAction>,
    done: PackAction,
    window: &mut Window,
    cx: &mut App,
) {
    let task = review_source(path, cx);
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            if let Err(e) = cx.update(|w, cx| match result {
                Ok(LocalReview::Extension(source)) => match extension {
                    Some(review) => review(source, w, cx),
                    None => notify_warning(t("settings.addons.packs.extension_in_addons"), w, cx),
                },
                Ok(LocalReview::NeedsFixes {
                    path,
                    folder,
                    report,
                }) => done(Ok(needs_fixes_outcome(path, folder, report)), w, cx),
                Ok(LocalReview::Pack(pack)) => confirm(pack, done, w, cx),
                Err(e) => done(Err(e), w, cx),
            }) {
                tracing::debug!("window closed during local addon inspection: {e:#}");
            }
        })
        .detach();
}

// Keep untrusted display strings from pushing the review controls off screen.
fn review_text(raw: &str) -> String {
    let mut chars = raw.chars().filter(|c| !c.is_control());
    let mut value: String = chars.by_ref().take(64).collect();
    if chars.next().is_some() {
        value.push('…');
    }
    value
}

fn confirm(pack: Arc<ReviewedPack>, done: PackAction, w: &mut Window, cx: &mut App) {
    let manifest = pack.manifest();
    let name = review_text(manifest.localized_name(&language()));
    let mut details = format!("{} · {}", manifest.id, review_text(&manifest.version));
    if !manifest.author.is_empty() {
        details.push_str(&format!(" · {}", review_text(&manifest.author)));
    }
    if pack.converted() {
        details.push_str(&format!("\n{}", t("settings.addons.packs.legacy_copy")));
        if let Some(seed) = manifest
            .seed
            .as_ref()
            .or_else(|| manifest.bigpicture_seed())
        {
            details.push_str(&format!(
                "\n{}  {}  {}  {}",
                seed.background, seed.surface, seed.foreground, seed.accent
            ));
        }
        if let Some(layout) = manifest
            .bigpicture
            .as_ref()
            .and_then(|bp| bp.layout_preset.as_deref())
        {
            details.push_str(&format!(" · {}", review_text(layout)));
        }
    }
    let spec = ConfirmModalSpec::new(
        "addons-local-pack",
        IconName::Package,
        t_args("settings.addons.consent.install_title", &[("name", &name)]),
        details.into(),
        t("settings.addons.action.cancel"),
        t("settings.addons.add"),
    );
    open_confirm_modal(
        spec,
        Rc::new(move |w, cx| {
            let backend = irori_ui::backend(cx);
            let service = backend.packs.clone();
            let pack = Arc::clone(&pack);
            let done = Rc::clone(&done);
            let task = irori_ui::run(cx, async move {
                backend
                    .spawn_blocking(move || pack.install(&service))
                    .await
                    .context("install reviewed local pack")?
            });
            w.spawn(cx, async move |cx| {
                let result = task
                    .await
                    .map(|pack| LocalPackImportOutcome::Installed(Box::new(pack)));
                if let Err(e) = cx.update(|w, cx| done(result, w, cx)) {
                    tracing::debug!("window closed during local pack install: {e:#}");
                }
            })
            .detach();
        }),
        w,
        cx,
    );
}

#[cfg(test)]
#[path = "local_import_tests.rs"]
mod tests;
