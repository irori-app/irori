//! One bounded refresh per view. Offline or failed refreshes can show the
//! last signed index, but never authorize an install from a stale listing.
use super::*;
use crate::trial_bar::{now_unix_secs, open_trust_store};

impl CatalogBrowserView {
    pub fn refresh_catalog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.status.is_loading() {
            return;
        }
        if !cx.has_global::<irori_ui::state::AppState>() {
            self.state.set_offline();
            cx.notify();
            return;
        }
        let offline = crate::trial_bar::catalog_offline();
        self.state.status = CatalogStatus::Loading;
        cx.notify();
        let base = self.source.base_url.trim_end_matches('/').to_owned();
        let root = self.source.bootstrap_root.clone();
        let trust_root = root.clone();
        let state_dir = irori_core::Paths::get().state_dir();
        let packs = ensure_runtime(cx).packs.clone();
        let backend = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            let outcome = if offline {
                None
            } else {
                let consent = Some(crate::ops::consent_store(&backend));
                Some(
                    fetch_and_verify_catalog(&base, &state_dir, root.clone(), &packs, consent)
                        .await,
                )
            };
            let mut changed = false;
            let mut cached = None;
            if let Some(CatalogRefreshOutcome::Verified(v, _, installed)) = &outcome {
                changed = crate::ops::enforce_revocations(&backend, installed, &v.payload.revoked)
                    .await?;
            } else {
                cached = backend
                    .spawn_blocking(move || {
                        open_trust_store(&state_dir, root)?.cached_catalog(now_unix_secs())
                    })
                    .await?
                    .unwrap_or_else(|error| {
                        tracing::debug!("no usable signed index: {error}");
                        None
                    });
            }
            Ok((outcome, cached, changed))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let upd = this.update(cx, |s, cx| {
                let (outcome, cached, changed) = match result {
                    Ok(result) => result,
                    Err(e) => {
                        s.state.record_fetch_error(format!("{e:#}"));
                        cx.notify();
                        return;
                    }
                };
                let local = s
                    .installed
                    .as_ref()
                    .and_then(|local| local.upgrade())
                    .and_then(|view| hub::inventory(view.read(cx)));
                if let Some((index, stale)) = cached {
                    s.state.apply_verified_catalog(
                        &index,
                        None,
                        local.as_deref().unwrap_or_default(),
                    );
                    let expired = now_unix_secs().saturating_sub(index.payload.expires_at);
                    s.verified_catalog = None;
                    if stale {
                        s.state.status = CatalogStatus::ExpiredSnapshot {
                            expired_for_secs: expired.max(0),
                        };
                        cx.notify();
                        return;
                    }
                }
                match outcome {
                    Some(CatalogRefreshOutcome::Verified(v, m, inst)) => {
                        s.state.apply_verified_catalog(
                            &v,
                            m.as_ref(),
                            local.as_deref().unwrap_or(&inst),
                        );
                        s.verified_catalog = Some(Arc::clone(&v));
                        set_cached_verified_catalog(v, trust_root, cx);
                        if changed {
                            crate::view::notify_addons_changed(cx);
                        } else if let Some(view) = s.installed.as_ref().and_then(|v| v.upgrade()) {
                            // The shortcuts use the newly verified metadata.
                            view.update(cx, |_, cx| cx.notify());
                        }
                    }
                    Some(CatalogRefreshOutcome::CatalogError(e)) => {
                        s.state.record_catalog_error(&e)
                    }
                    Some(CatalogRefreshOutcome::FetchError(d)) => s.state.record_fetch_error(d),
                    None => s.state.set_offline(),
                }
                cx.notify();
            });
            if let Err(err) = upd {
                tracing::debug!("catalog view dropped before refresh: {err:#}");
            }
        })
        .detach();
    }
}
