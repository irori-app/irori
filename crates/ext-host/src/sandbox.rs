//! Per-extension isolated QuickJS runtime with memory, stack, and deadline
//! interrupt enforcement.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use rquickjs::{Context, Runtime};
use serde_json::Value;

use crate::manifest::{ExtensionManifest, UiSlotKind};

/// Default per-extension heap memory ceiling (32 MiB).
pub const DEFAULT_MEMORY_LIMIT_BYTES: usize = 32 * 1024 * 1024;
/// Default per-extension JS call stack limit (512 KiB).
pub const DEFAULT_STACK_LIMIT_BYTES: usize = 512 * 1024;
/// Default deadline for UI slot render / action hooks (150 ms).
pub const UI_HOOK_TIMEOUT_MS: u64 = 150;
/// Default deadline for background data hooks (5,000 ms).
pub const DATA_HOOK_TIMEOUT_MS: u64 = 5_000;
/// Maximum JavaScript bundle size accepted by `load_extension` (1 MiB).
pub const MAX_BUNDLE_BYTES: usize = 1024 * 1024;

struct LoadedExtension {
    manifest: ExtensionManifest,
    runtime: Runtime,
    context: Context,
}

/// Manages isolated QuickJS runtimes keyed by extension ID. Each extension has
/// its own `Runtime` and `Context` with zero shared JS globals, no filesystem,
/// no subprocesses, and no raw sockets.
pub struct ExtensionRegistry {
    memory_limit: usize,
    stack_limit: usize,
    extensions: HashMap<String, LoadedExtension>,
}

impl Default for ExtensionRegistry {
    fn default() -> Self {
        Self::new(DEFAULT_MEMORY_LIMIT_BYTES, DEFAULT_STACK_LIMIT_BYTES)
    }
}

impl ExtensionRegistry {
    pub fn new(memory_limit: usize, stack_limit: usize) -> Self {
        Self {
            memory_limit,
            stack_limit,
            extensions: HashMap::new(),
        }
    }

    pub fn loaded_count(&self) -> usize {
        self.extensions.len()
    }

    /// Create a fresh QuickJS runtime for `manifest` and evaluate its JS bundle
    /// under strict memory, stack, and deadline caps.
    pub fn load_extension(&mut self, manifest: ExtensionManifest, bundle: &str) -> Result<()> {
        manifest.validate()?;
        if bundle.len() > MAX_BUNDLE_BYTES {
            bail!(
                "extension '{}' bundle ({} bytes) exceeds {MAX_BUNDLE_BYTES} byte limit",
                manifest.id,
                bundle.len()
            );
        }

        let runtime = Runtime::new().context("creating QuickJS runtime")?;
        runtime.set_memory_limit(self.memory_limit);
        runtime.set_max_stack_size(self.stack_limit);
        let context = Context::full(&runtime).context("creating QuickJS context")?;

        let timed_out = arm_deadline(&runtime, Duration::from_millis(DATA_HOOK_TIMEOUT_MS));
        let eval_res = context.with(|ctx| -> Result<()> {
            let prelude = r#"
                globalThis.__irori_hooks = Object.create(null);
                globalThis.irori = Object.freeze({
                    registerHook(name, fn) {
                        if (typeof name !== 'string' || typeof fn !== 'function') {
                            throw new TypeError('registerHook(name, fn) requires a string and function');
                        }
                        globalThis.__irori_hooks[name] = fn;
                    }
                });
            "#;
            ctx.eval::<(), _>(prelude)
                .map_err(|e| format_js_error(&ctx, e))?;
            ctx.eval::<(), _>(bundle)
                .map_err(|e| format_js_error(&ctx, e))?;
            Ok(())
        });
        runtime.set_interrupt_handler(None);
        if timed_out.load(Ordering::Acquire) {
            bail!("extension '{}' timed out during load", manifest.id);
        }
        eval_res?;

        let id = manifest.id.clone();
        self.extensions.insert(
            id,
            LoadedExtension {
                manifest,
                runtime,
                context,
            },
        );
        Ok(())
    }

    pub fn unload_extension(&mut self, id: &str) -> bool {
        self.extensions.remove(id).is_some()
    }

    /// Invoke a registered hook on extension `id` after verifying default-deny
    /// permissions, bounded by `timeout_ms` (defaulting to 150 ms for UI hooks
    /// and 5,000 ms for background hooks).
    pub fn invoke_hook(
        &self,
        id: &str,
        hook: &str,
        payload: &Value,
        requested_slot: Option<UiSlotKind>,
        timeout_ms: Option<u64>,
    ) -> Result<Value> {
        let ext = self
            .extensions
            .get(id)
            .ok_or_else(|| anyhow!("extension '{id}' is not loaded"))?;
        ext.manifest.authorize_hook(hook, requested_slot)?;

        let default_ms = if matches!(hook, "ui.slot" | "ui.action") {
            UI_HOOK_TIMEOUT_MS
        } else {
            DATA_HOOK_TIMEOUT_MS
        };
        let deadline = Duration::from_millis(timeout_ms.unwrap_or(default_ms).min(30_000));
        let hook_json = serde_json::to_string(hook).context("encoding hook name")?;
        let payload_json = serde_json::to_string(payload).context("encoding hook payload")?;

        let timed_out = arm_deadline(&ext.runtime, deadline);
        let call_res = ext.context.with(|ctx| -> Result<String> {
            let script = format!(
                r#"(function() {{
                    const fn = globalThis.__irori_hooks[{hook_json}];
                    if (typeof fn !== 'function') {{
                        return "null";
                    }}
                    const out = fn({payload_json});
                    const encoded = JSON.stringify(out === undefined ? null : out);
                    return encoded === undefined ? "null" : encoded;
                }})()"#
            );
            ctx.eval::<String, _>(script)
                .map_err(|e| format_js_error(&ctx, e))
        });
        ext.runtime.set_interrupt_handler(None);

        if timed_out.load(Ordering::Acquire) {
            bail!(
                "extension '{id}' hook '{hook}' exceeded {} ms deadline",
                deadline.as_millis()
            );
        }
        let raw_json = call_res?;
        serde_json::from_str(&raw_json).context("parsing hook JSON result")
    }
}

fn arm_deadline(runtime: &Runtime, limit: Duration) -> Arc<AtomicBool> {
    let deadline = Instant::now() + limit;
    let tripped = Arc::new(AtomicBool::new(false));
    let tripped_cb = tripped.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || {
        if Instant::now() >= deadline {
            tripped_cb.store(true, Ordering::Release);
            true
        } else {
            false
        }
    })));
    tripped
}

fn format_js_error(ctx: &rquickjs::Ctx<'_>, err: rquickjs::Error) -> anyhow::Error {
    if matches!(err, rquickjs::Error::Exception) {
        let caught = ctx.catch();
        if let Some(exc) = caught.as_exception() {
            let msg = exc.message().unwrap_or_else(|| "JS exception".to_owned());
            return anyhow!("{msg}");
        }
    }
    anyhow!("QuickJS error: {err}")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::manifest::ExtensionPermissions;

    fn sample_manifest(id: &str, permissions: ExtensionPermissions) -> ExtensionManifest {
        ExtensionManifest {
            manifest_version: 1,
            id: id.into(),
            name: format!("Ext {id}"),
            version: "0.1.0".into(),
            api_version: "1".into(),
            entry: "dist/index.js".into(),
            permissions,
        }
    }

    #[test]
    fn loads_and_invokes_metadata_and_ui_slot_hooks() {
        let mut reg = ExtensionRegistry::default();
        let manifest = sample_manifest(
            "community.test",
            ExtensionPermissions {
                library_read: true,
                ui_slots: vec![UiSlotKind::GameCardBadge],
                ..Default::default()
            },
        );
        reg.load_extension(
            manifest,
            r#"
            irori.registerHook("metadata.resolve", (p) => ({ score: 95, id: p.id }));
            irori.registerHook("ui.slot", (p) => ({ type: "badge", label: "HLTB 12h", game: p.game_id }));
            "#,
        )
        .unwrap();

        let meta = reg
            .invoke_hook(
                "community.test",
                "metadata.resolve",
                &json!({ "id": "steam:440" }),
                None,
                None,
            )
            .unwrap();
        assert_eq!(meta, json!({ "score": 95, "id": "steam:440" }));

        let badge = reg
            .invoke_hook(
                "community.test",
                "ui.slot",
                &json!({ "game_id": "steam:440" }),
                Some(UiSlotKind::GameCardBadge),
                None,
            )
            .unwrap();
        assert_eq!(badge["type"], "badge");
        assert_eq!(badge["label"], "HLTB 12h");
    }

    #[test]
    fn default_deny_blocks_ungranted_capabilities_and_slots() {
        let mut reg = ExtensionRegistry::default();
        let manifest = sample_manifest("community.locked", ExtensionPermissions::default());
        reg.load_extension(
            manifest,
            r#"irori.registerHook("metadata.resolve", () => ({}));"#,
        )
        .unwrap();

        let err = reg
            .invoke_hook(
                "community.locked",
                "metadata.resolve",
                &json!({}),
                None,
                None,
            )
            .unwrap_err();
        assert!(err.to_string().contains("library_read"));

        let slot_err = reg
            .invoke_hook(
                "community.locked",
                "ui.slot",
                &json!({}),
                Some(UiSlotKind::GamePageSection),
                None,
            )
            .unwrap_err();
        assert!(slot_err.to_string().contains("ui_slots"));
    }

    #[test]
    fn enforces_interrupt_deadline_memory_cap_and_isolation() {
        let mut reg = ExtensionRegistry::new(2 * 1024 * 1024, DEFAULT_STACK_LIMIT_BYTES);
        let perms = ExtensionPermissions {
            library_read: true,
            ..Default::default()
        };
        reg.load_extension(
            sample_manifest("community.a", perms.clone()),
            r#"
            globalThis.secret = "from-a";
            irori.registerHook("metadata.resolve", () => ({ secret: globalThis.secret }));
            "#,
        )
        .unwrap();
        reg.load_extension(
            sample_manifest("community.b", perms.clone()),
            r#"
            irori.registerHook("metadata.resolve", () => ({ leaked: typeof globalThis.secret }));
            "#,
        )
        .unwrap();
        let out_b = reg
            .invoke_hook("community.b", "metadata.resolve", &json!({}), None, None)
            .unwrap();
        assert_eq!(out_b["leaked"], "undefined");

        // Infinite loop interrupted by deadline watchdog.
        reg.load_extension(
            sample_manifest("community.loop", perms.clone()),
            r#"irori.registerHook("metadata.resolve", () => { while (true) {} });"#,
        )
        .unwrap();
        let loop_err = reg
            .invoke_hook(
                "community.loop",
                "metadata.resolve",
                &json!({}),
                None,
                Some(50),
            )
            .unwrap_err();
        assert!(loop_err.to_string().contains("deadline"));

        // Memory exhaustion caught cleanly by 2 MiB heap cap.
        reg.load_extension(
            sample_manifest("community.oom", perms),
            r#"irori.registerHook("metadata.resolve", () => {
                const chunks = [];
                for (let i = 0; i < 1000; i++) chunks.push("x".repeat(65536));
                return chunks.length;
            });"#,
        )
        .unwrap();
        assert!(
            reg.invoke_hook(
                "community.oom",
                "metadata.resolve",
                &json!({}),
                None,
                Some(500)
            )
            .is_err()
        );
    }
}
