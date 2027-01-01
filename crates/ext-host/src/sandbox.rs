//! Per-extension isolated async QuickJS runtime (`AsyncRuntime` +
//! `AsyncContext`) with memory (32 MiB / 64 MiB for `store_adapter`), stack
//! (512 KiB), bundle (2 MiB), total execution deadline + atomic synchronous
//! interrupt enforcement, and async reverse-RPC bridging back to the host.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use irori_helper_ipc::multiplex::{ReverseRpcLimiter, RpcClient};
use rquickjs::{AsyncContext, AsyncRuntime, Ctx, Exception, Function, Persistent, Promise};
use serde_json::Value;

#[cfg(test)]
use crate::manifest::{DEFAULT_MEMORY_LIMIT_BYTES, STORE_ADAPTER_MEMORY_LIMIT_BYTES};
use crate::manifest::{ExtensionManifest, UiSlotKind};

/// Default per-extension JS call stack limit (512 KiB).
pub const DEFAULT_STACK_LIMIT_BYTES: usize = 512 * 1024;
/// Default deadline for UI slot render / action hooks (150 ms).
pub const UI_HOOK_TIMEOUT_MS: u64 = 150;
/// Default deadline for background data hooks (5,000 ms).
pub const DATA_HOOK_TIMEOUT_MS: u64 = 5_000;
/// Maximum allowed per-invocation deadline (30,000 ms).
pub const MAX_HOOK_TIMEOUT_MS: u64 = 30_000;
/// Maximum JavaScript bundle size accepted by `load_extension` (2 MiB).
pub const MAX_BUNDLE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone)]
struct ActiveInvocation {
    invocation_id: String,
    deadline_at: Instant,
    interrupt_flag: Arc<AtomicBool>,
    limiter: ReverseRpcLimiter,
}

struct LoadedExtension {
    observed: Arc<AtomicU8>,
    manifest: ExtensionManifest,
    #[cfg(test)]
    memory_limit: usize,
    // Declared before `context` and `runtime` so the persistent JS function
    // handle drops before its owning QuickJS context/runtime.
    dispatcher: Persistent<Function<'static>>,
    context: AsyncContext,
    runtime: AsyncRuntime,
    active_invocation: Arc<Mutex<Option<ActiveInvocation>>>,
}

/// Manages isolated async QuickJS runtimes keyed by extension ID. Each
/// extension owns its own `AsyncRuntime` and `AsyncContext` with zero shared
/// JS globals, no filesystem, no subprocesses, and no raw sockets.
pub struct ExtensionRegistry {
    memory_limit_override: Option<usize>,
    stack_limit: usize,
    rpc_client: Option<RpcClient>,
    shutdown_flag: Arc<AtomicBool>,
    extensions: HashMap<String, LoadedExtension>,
}

impl Default for ExtensionRegistry {
    fn default() -> Self {
        Self::new(None, DEFAULT_STACK_LIMIT_BYTES)
    }
}

impl ExtensionRegistry {
    pub fn new(memory_limit_override: Option<usize>, stack_limit: usize) -> Self {
        Self {
            memory_limit_override,
            stack_limit,
            rpc_client: None,
            shutdown_flag: Arc::new(AtomicBool::new(false)),
            extensions: HashMap::new(),
        }
    }

    pub fn with_rpc_client(mut self, client: RpcClient) -> Self {
        self.rpc_client = Some(client);
        self
    }

    pub fn shutdown_flag(&self) -> Arc<AtomicBool> {
        self.shutdown_flag.clone()
    }

    pub fn loaded_count(&self) -> usize {
        self.extensions.len()
    }

    #[cfg(test)]
    pub fn memory_limit_for(&self, id: &str) -> Option<usize> {
        self.extensions.get(id).map(|e| e.memory_limit)
    }

    /// Create a fresh async QuickJS runtime for `manifest` and evaluate its JS
    /// bundle under strict memory, stack, bundle-size, and deadline caps.
    pub async fn load_extension(
        &mut self,
        manifest: ExtensionManifest,
        bundle: &str,
    ) -> Result<()> {
        manifest.validate()?;
        let settings_json = serde_json::to_string(&manifest.settings)?;
        if bundle.len() > MAX_BUNDLE_BYTES {
            bail!(
                "extension '{}' bundle ({} bytes) exceeds {MAX_BUNDLE_BYTES} byte limit",
                manifest.id,
                bundle.len()
            );
        }

        let memory_limit = self
            .memory_limit_override
            .unwrap_or_else(|| manifest.heap_limit_bytes());
        let runtime = AsyncRuntime::new().context("creating async QuickJS runtime")?;
        runtime.set_memory_limit(memory_limit).await;
        runtime.set_max_stack_size(self.stack_limit).await;
        let context = AsyncContext::full(&runtime)
            .await
            .context("creating async QuickJS context")?;

        let active_invocation: Arc<Mutex<Option<ActiveInvocation>>> = Arc::new(Mutex::new(None));
        let deadline_at = Instant::now() + Duration::from_millis(DATA_HOOK_TIMEOUT_MS);
        let timed_out = arm_deadline(&runtime, deadline_at, self.shutdown_flag.clone()).await;

        let rpc_client = self.rpc_client.clone();
        let active_for_host = active_invocation.clone();
        let shutdown_for_host = self.shutdown_flag.clone();
        let bundle_owned = bundle.to_owned();

        let observed = Arc::new(AtomicU8::new(0));
        let eval_res = context
            .with(|ctx| -> Result<Persistent<Function<'static>>> {
                // Transfer data before running any addon code. No interpolation
                // into the script, and no temporary global visible to the addon.
                ctx.globals().set("__irori_settings_json", settings_json)?;
                let host_call =
                    make_host_bridge(&ctx, rpc_client, active_for_host, shutdown_for_host)?;
                eval_prelude_and_bundle(&ctx, host_call, &bundle_owned, observed.clone())
            })
            .await;

        runtime.set_interrupt_handler(None).await;
        if self.shutdown_flag.load(Ordering::Acquire) {
            bail!("extension host shutting down during load");
        }
        if timed_out.load(Ordering::Acquire) {
            bail!("extension '{}' timed out during load", manifest.id);
        }
        let dispatcher = eval_res?;

        let id = manifest.id.clone();
        self.extensions.insert(
            id,
            LoadedExtension {
                observed,
                manifest,
                #[cfg(test)]
                memory_limit,
                dispatcher,
                context,
                runtime,
                active_invocation,
            },
        );
        Ok(())
    }

    pub fn observed_hooks(&self, id: &str) -> Option<u8> {
        self.extensions
            .get(id)
            .map(|ext| ext.observed.load(Ordering::Relaxed))
    }

    pub fn unload_extension(&mut self, id: &str) -> bool {
        self.extensions.remove(id).is_some()
    }

    /// Invoke a sync or async registered hook on extension `id` after verifying
    /// default-deny permissions, enforcing both the total execution deadline
    /// and the atomic synchronous interrupt flag, and supporting awaited host
    /// reverse-RPC calls.
    pub async fn invoke_hook(
        &self,
        id: &str,
        hook: &str,
        payload: &Value,
        requested_slot: Option<UiSlotKind>,
        timeout_ms: Option<u64>,
        invocation_id: Option<&str>,
    ) -> Result<Value> {
        let ext = self
            .extensions
            .get(id)
            .ok_or_else(|| anyhow!("extension '{id}' is not loaded"))?;
        ext.manifest.authorize_hook(hook, requested_slot.as_ref())?;

        let default_ms = if matches!(hook, "ui.slot" | "ui.action") {
            UI_HOOK_TIMEOUT_MS
        } else {
            DATA_HOOK_TIMEOUT_MS
        };
        let deadline =
            Duration::from_millis(timeout_ms.unwrap_or(default_ms).min(MAX_HOOK_TIMEOUT_MS));
        let deadline_at = Instant::now() + deadline;
        let payload_json = serde_json::to_string(payload).context("encoding hook payload")?;

        let timed_out = arm_deadline(&ext.runtime, deadline_at, self.shutdown_flag.clone()).await;
        let inv_id = invocation_id.unwrap_or("default").to_owned();
        let _inv_guard = ActiveInvocationGuard::enter(
            ext.active_invocation.clone(),
            ActiveInvocation {
                invocation_id: inv_id,
                deadline_at,
                interrupt_flag: timed_out.clone(),
                limiter: ReverseRpcLimiter::default(),
            },
        );

        let dispatcher = ext.dispatcher.clone();
        let exec_fut = ext.context.async_with(async |ctx| -> Result<String> {
            let dispatch: Function<'_> = dispatcher
                .restore(&ctx)
                .map_err(|e| format_js_error(&ctx, e))?;
            let promise: Promise<'_> = dispatch
                .call((hook, payload_json.as_str()))
                .map_err(|e| format_js_error(&ctx, e))?;
            promise
                .into_future::<String>()
                .await
                .map_err(|e| format_js_error(&ctx, e))
        });

        let sleep_deadline = tokio::time::Instant::from_std(deadline_at);
        let outcome = if let Some(client) = &self.rpc_client {
            tokio::select! {
                res = exec_fut => ExecOutcome::Finished(res),
                () = tokio::time::sleep_until(sleep_deadline) => {
                    timed_out.store(true, Ordering::Release);
                    ExecOutcome::TimedOut
                }
                () = client.closed() => {
                    self.shutdown_flag.store(true, Ordering::Release);
                    ExecOutcome::PeerClosed
                }
            }
        } else {
            tokio::select! {
                res = exec_fut => ExecOutcome::Finished(res),
                () = tokio::time::sleep_until(sleep_deadline) => {
                    timed_out.store(true, Ordering::Release);
                    ExecOutcome::TimedOut
                }
            }
        };

        ext.runtime.set_interrupt_handler(None).await;

        match outcome {
            ExecOutcome::PeerClosed => bail!("extension host stdin closed during hook '{hook}'"),
            ExecOutcome::TimedOut => bail!(
                "extension '{id}' hook '{hook}' exceeded {} ms deadline",
                deadline.as_millis()
            ),
            ExecOutcome::Finished(res) => {
                if self.shutdown_flag.load(Ordering::Acquire) {
                    bail!("extension host shutting down during hook '{hook}'");
                }
                if timed_out.load(Ordering::Acquire) {
                    bail!(
                        "extension '{id}' hook '{hook}' exceeded {} ms deadline",
                        deadline.as_millis()
                    );
                }
                let raw_json = match res {
                    Ok(Ok(json_str)) => json_str,
                    Ok(Err(err)) => return Err(err),
                    Err(job_err) => {
                        let msg = ext
                            .context
                            .with(|ctx| match job_err.into_value(&ctx) {
                                Ok(val) => val
                                    .as_exception()
                                    .and_then(|e| e.message())
                                    .unwrap_or_else(|| "JS async job error".to_owned()),
                                Err(e) => format!("JS async job error: {e}"),
                            })
                            .await;
                        bail!("{msg}");
                    }
                };
                serde_json::from_str(&raw_json).context("parsing hook JSON result")
            }
        }
    }
}

enum ExecOutcome {
    Finished(std::result::Result<Result<String>, rquickjs::runtime::JobError>),
    TimedOut,
    PeerClosed,
}

struct ActiveInvocationGuard {
    slot: Arc<Mutex<Option<ActiveInvocation>>>,
}

impl ActiveInvocationGuard {
    fn enter(slot: Arc<Mutex<Option<ActiveInvocation>>>, inv: ActiveInvocation) -> Self {
        let mut guard = lock_unpoisoned(&slot);
        *guard = Some(inv);
        drop(guard);
        Self { slot }
    }
}

impl Drop for ActiveInvocationGuard {
    fn drop(&mut self) {
        let mut guard = lock_unpoisoned(&self.slot);
        *guard = None;
    }
}

fn make_host_bridge<'js>(
    ctx: &Ctx<'js>,
    rpc_client: Option<RpcClient>,
    active_invocation: Arc<Mutex<Option<ActiveInvocation>>>,
    shutdown_flag: Arc<AtomicBool>,
) -> Result<Function<'js>> {
    Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>,
              method: String,
              params_json: String|
              -> rquickjs::Result<Promise<'js>> {
            let (promise, resolve, reject) = ctx.promise()?;
            let rpc = rpc_client.clone();
            let active = active_invocation.clone();
            let shutdown = shutdown_flag.clone();
            let ctx_clone = ctx.clone();

            ctx.spawn(async move {
                let res = perform_reverse_rpc(rpc, active, shutdown, method, params_json).await;
                match res {
                    Ok(json_str) => {
                        if let Err(e) = resolve.call::<_, ()>((json_str,)) {
                            tracing::debug!("failed to resolve hostCall promise: {e}");
                        }
                    }
                    Err(msg) => {
                        let err_val = Exception::from_message(ctx_clone.clone(), &msg)
                            .map(rquickjs::Exception::into_value)
                            .unwrap_or_else(|_| rquickjs::Value::new_null(ctx_clone.clone()));
                        if let Err(e) = reject.call::<_, ()>((err_val,)) {
                            tracing::debug!("failed to reject hostCall promise: {e}");
                        }
                    }
                }
            });
            Ok(promise)
        },
    )
    .map_err(|e| format_js_error(ctx, e))
}

async fn perform_reverse_rpc(
    rpc_client: Option<RpcClient>,
    active_invocation: Arc<Mutex<Option<ActiveInvocation>>>,
    shutdown_flag: Arc<AtomicBool>,
    method: String,
    params_json: String,
) -> std::result::Result<String, String> {
    if shutdown_flag.load(Ordering::Acquire) {
        return Err("extension host is shutting down".to_owned());
    }
    let Some(client) = rpc_client else {
        return Err("host reverse-RPC transport is not connected".to_owned());
    };
    let inv = {
        let guard = lock_unpoisoned(&active_invocation);
        guard.clone()
    }
    .ok_or_else(|| "host reverse-RPC calls are only permitted during hook execution".to_owned())?;

    if inv.interrupt_flag.load(Ordering::Acquire) {
        return Err("execution interrupted".to_owned());
    }
    let _permit = inv
        .limiter
        .try_acquire(Some(&inv.invocation_id))
        .map_err(|e| e.to_string())?;

    let remaining = inv.deadline_at.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        inv.interrupt_flag.store(true, Ordering::Release);
        return Err("execution deadline exceeded before reverse-RPC".to_owned());
    }

    let mut params: Value = serde_json::from_str(&params_json)
        .map_err(|e| format!("invalid reverse-RPC params: {e}"))?;
    let Some(obj) = params.as_object_mut() else {
        return Err("reverse-RPC params must be a JSON object".to_owned());
    };
    obj.insert(
        "_invocation_id".to_owned(),
        Value::String(inv.invocation_id.clone()),
    );

    let value = client
        .call(&method, params, remaining)
        .await
        .map_err(|e| e.to_string())?;
    serde_json::to_string(&value).map_err(|e| format!("encoding reverse-RPC result: {e}"))
}

fn eval_prelude_and_bundle<'js>(
    ctx: &Ctx<'js>,
    host_call: Function<'js>,
    bundle: &str,
    observed: Arc<AtomicU8>,
) -> Result<Persistent<Function<'static>>> {
    // Capture `JSON.parse`, `JSON.stringify`, the hook registry, and the host
    // bridge inside a closure before untrusted extension code runs so
    // monkey-patching `globalThis.JSON` or `globalThis.__irori_*` cannot tamper
    // with dispatch or reverse-RPC serialization.
    let prelude_factory = r#"
        (function(__hostCall, __record) {
            const __hooks = Object.create(null);
            const __jsonParse = JSON.parse;
            const __jsonStringify = JSON.stringify;
            const settings = Object.assign(Object.create(null), __jsonParse(globalThis.__irori_settings_json));
            delete globalThis.__irori_settings_json;
            globalThis.irori = Object.freeze({
                settings: Object.freeze(settings),
                capabilities() {
                    return Object.freeze({ api: 1, collectionValues: true, paletteSearch: true, desktopReview: true });
                },
                registerHook(name, fn) {
                    if (typeof name !== 'string' || typeof fn !== 'function') {
                        throw new TypeError('registerHook(name, fn) requires a string and function');
                    }
                    __hooks[name] = fn;
                    if (name.length <= 32) __record(name);
                },
                async callHost(method, params) {
                    if (typeof method !== 'string' || method.length === 0) {
                        throw new TypeError('callHost(method, params) requires a non-empty method string');
                    }
                    const payload = __jsonStringify(params === undefined ? {} : params);
                    const raw = await __hostCall(method, payload);
                    return __jsonParse(raw);
                }
            });
            return async function(hook, payloadJson) {
                const fn = __hooks[hook];
                if (typeof fn !== 'function') {
                    return "null";
                }
                const payload = __jsonParse(payloadJson);
                const out = await fn(payload);
                const encoded = __jsonStringify(out === undefined ? null : out);
                return encoded === undefined ? "null" : encoded;
            };
        })
    "#;
    let init: Function<'js> = ctx
        .eval(prelude_factory)
        .map_err(|e| format_js_error(ctx, e))?;
    // No enumeration or serialization of attacker-controlled names. Record
    // registrations even when made by an async callback after initial load.
    let record = Function::new(ctx.clone(), move |name: rquickjs::String<'js>| {
        if let Ok(name) = name.to_string() {
            observed.fetch_or(
                irori_helper_ipc::extension_events::observed_hook_bit(&name),
                Ordering::Relaxed,
            );
        }
    })
    .map_err(|e| format_js_error(ctx, e))?;
    let dispatch: Function<'js> = init
        .call((host_call, record))
        .map_err(|e| format_js_error(ctx, e))?;
    let persistent = Persistent::save(ctx, dispatch);
    ctx.eval::<(), _>(bundle)
        .map_err(|e| format_js_error(ctx, e))?;
    Ok(persistent)
}

async fn arm_deadline(
    runtime: &AsyncRuntime,
    deadline: Instant,
    shutdown_flag: Arc<AtomicBool>,
) -> Arc<AtomicBool> {
    let tripped = Arc::new(AtomicBool::new(false));
    let tripped_cb = tripped.clone();
    runtime
        .set_interrupt_handler(Some(Box::new(move || {
            if shutdown_flag.load(Ordering::Acquire)
                || tripped_cb.load(Ordering::Acquire)
                || Instant::now() >= deadline
            {
                tripped_cb.store(true, Ordering::Release);
                true
            } else {
                false
            }
        })))
        .await;
    tripped
}

fn format_js_error(ctx: &Ctx<'_>, err: rquickjs::Error) -> anyhow::Error {
    if matches!(err, rquickjs::Error::Exception) {
        let caught = ctx.catch();
        if let Some(exc) = caught.as_exception() {
            let msg = exc.message().unwrap_or_else(|| "JS exception".to_owned());
            return anyhow!("{msg}");
        }
    }
    anyhow!("QuickJS error: {err}")
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod tests;
