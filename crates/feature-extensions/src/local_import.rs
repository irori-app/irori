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
mod tests {
    use super::*;
    use gpui_kit::{
        AppContext as _, Bounds, Context, IntoElement, Modifiers, Render, TestAppContext,
        VisualTestContext, WindowBounds, WindowOptions,
        component::{Root, Theme, ThemeMode, WindowExt as _},
        div, px, size,
    };

    struct Body;

    impl Render for Body {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui_kit::test]
    fn legacy_review_fits_small_window_and_cancels_without_install(cx: &mut TestAppContext) {
        let tmp = tempfile::tempdir().unwrap();
        static PROFILE: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
        let profile = PROFILE.get_or_init(|| tempfile::tempdir().unwrap());
        let _ = irori_core::Paths::init(irori_core::Paths::under(profile.path()));
        let theme = tmp.path().join("old.irori-theme.json");
        std::fs::write(&theme, r#"{"format":"irori-bigpicture-theme","version":1,"name":"São João","layout":"cinema"}"#).unwrap();
        let LocalReview::Pack(copy) = review_local_source(&theme).unwrap() else {
            panic!()
        };
        let dest = irori_core::Paths::get()
            .data
            .join("packs")
            .join(&copy.manifest().id);
        cx.update(|cx| {
            gpui_kit::init(cx);
            // Measure the final hit targets, independent of wall-clock entrance animation.
            cx.set_reduce_motion(true);
            crate::init(cx);
        });
        for (width, height) in [
            (960., 600.),
            (1280., 800.),
            (1920., 1080.),
            (2520., 1080.),
            (3840., 1080.),
        ] {
            for mode in [ThemeMode::Light, ThemeMode::Dark] {
                let (handle, _) = cx.update(|cx| {
                    Theme::change(mode, None, cx);
                    let options = WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                            None,
                            size(px(width), px(height)),
                            cx,
                        ))),
                        ..Default::default()
                    };
                    gpui_kit::open_window(options, cx, |w, cx| {
                        let body = cx.new(|_| Body);
                        cx.new(|cx| Root::new(body, w, cx))
                    })
                    .unwrap()
                });
                let mut vcx = VisualTestContext::from_window(handle, cx);
                vcx.update(|w, cx| {
                    w.set_rem_size(px(22.));
                    confirm(
                        Arc::clone(&copy),
                        Rc::new(|_, _, _| panic!("cancel reached install")),
                        w,
                        cx,
                    );
                });
                vcx.run_until_parked();
                for _ in 0..2 {
                    vcx.update(|w, cx| {
                        w.refresh();
                        let _ = w.draw(cx);
                    });
                }
                for id in ["addons-local-pack-cancel", "addons-local-pack-confirm"] {
                    let bounds = vcx.debug_bounds(id).unwrap();
                    assert!(
                        bounds.top() >= px(0.) && bounds.bottom() <= px(height),
                        "{bounds:?}"
                    );
                    assert!(
                        bounds.left() >= px(0.) && bounds.right() <= px(width),
                        "{bounds:?}"
                    );
                }
                let cancel = vcx.debug_bounds("addons-local-pack-cancel").unwrap();
                vcx.simulate_click(cancel.center(), Modifiers::default());
                vcx.run_until_parked();
                assert!(!vcx.update(|w, cx| w.has_active_dialog(cx)));
                assert!(!dest.exists());
            }
        }
    }
}
