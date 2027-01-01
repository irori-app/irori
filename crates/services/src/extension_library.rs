//! Connect worker requests to the backend without extending its lifetime.
use crate::Backend;
use anyhow::{Context as _, Result, ensure};
use irori_extensions::{ReverseRpcContext, host_api::library::LibraryHandler};
use irori_services_userdata::extension_library::{self as data, Operation};
use serde_json::{Value, json};
use std::sync::Arc;

pub(super) fn bind(backend: &Backend) {
    let Some(caps) = backend.ext_host.host_capabilities() else {
        return;
    };
    let weak = Arc::downgrade(&backend.0);
    let handler: LibraryHandler = Arc::new(move |ctx, method, params| {
        let backend = weak.upgrade().map(Backend);
        Box::pin(
            async move { dispatch(backend.context("library closed")?, ctx, method, params).await },
        )
    });
    caps.bind_library(handler);
}

enum Pending {
    Library(Operation),
    Downloads(Box<ReverseRpcContext>, String, Value),
}

async fn dispatch(
    backend: Backend,
    ctx: ReverseRpcContext,
    method: String,
    params: Value,
) -> Result<Value> {
    let b = backend.clone();
    let op = backend
        .spawn_blocking(move || {
            ensure!(
                b.ext_host.accepts_data_call(&ctx, &method),
                "data access revoked"
            );
            if method.starts_with("host.downloads.") {
                return Ok::<_, anyhow::Error>(Pending::Downloads(Box::new(ctx), method, params));
            }
            let _guard = (method == "host.sessions.add").then(|| b.lock_playtime_guards());
            let op = data::execute(
                &b.userdata,
                &b.library(),
                &ctx.key.ext_id,
                &method,
                params,
                irori_extensions::sha256_hex,
                |id| b.is_running(id),
            )?;
            Ok(Pending::Library(op))
        })
        .await??;
    match op {
        Pending::Downloads(ctx, method, params) => {
            crate::extension_downloads::dispatch(backend, *ctx, &method, params).await
        }
        Pending::Library(Operation::Reply(result)) => Ok(result),
        Pending::Library(Operation::History { key, start, count }) => Ok(data::history_page(
            backend.achievement_index().await.as_ref(),
            &key,
            start,
            count,
        )),
        Pending::Library(Operation::Import(id, rows)) => {
            let added = backend
                .achievement_store
                .import_history(id.key(), rows)
                .await?;
            if added > 0 {
                backend
                    .bus
                    .emit(irori_core::Event::AchievementProgressChanged(id));
            }
            Ok(json!({"added":added}))
        }
    }
}

#[cfg(test)]
mod tests;
