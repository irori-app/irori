//! Per-extension isolated async QuickJS runtime (`AsyncRuntime` + `AsyncContext`)
//! with memory/stack/bundle caps, turn-budget + deadline + interrupt enforcement,
//! bounded `setTimeout`, and async reverse-RPC bridging.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use irori_helper_ipc::multiplex::{ReverseRpcLimiter, RpcClient};
use rquickjs::{AsyncContext, AsyncRuntime, Ctx, Exception, Function, Persistent, Promise};
use serde_json::Value;
use tokio::sync::Notify;

#[cfg(test)]
use crate::manifest::{DEFAULT_MEMORY_LIMIT_BYTES, STORE_ADAPTER_MEMORY_LIMIT_BYTES};
use crate::manifest::{ExtensionManifest, UiSlotKind};

pub const DEFAULT_STACK_LIMIT_BYTES: usize = 512 * 1024;
pub const UI_HOOK_TIMEOUT_MS: u64 = 150;
pub const DATA_HOOK_TIMEOUT_MS: u64 = 5_000;
pub const MAX_HOOK_TIMEOUT_MS: u64 = 30_000;
pub const MAX_BUNDLE_BYTES: usize = 2 * 1024 * 1024;
pub const UI_TURN_BUDGET_MS: u64 = 50;
pub const COMMAND_TURN_BUDGET_MS: u64 = 500;
pub const MIN_TIMER_DELAY_MS: u64 = 100;
pub const MAX_ACTIVE_TIMERS: usize = 32;

const PRELUDE_JS: &str = include_str!("prelude.js");

struct TurnClock {
    budget: Duration,
    state: Mutex<(u32, Instant)>,
}

impl TurnClock {
    fn new(budget: Duration) -> Self {
        Self {
            budget,
            state: Mutex::new((0, Instant::now())),
        }
    }
    fn pause(&self) {
        let mut s = lock_unpoisoned(&self.state);
        s.0 = s.0.saturating_add(1);
    }
    fn resume(&self) {
        let mut s = lock_unpoisoned(&self.state);
        s.0 = s.0.saturating_sub(1);
        if s.0 == 0 {
            s.1 = Instant::now();
        }
    }
    fn exceeded(&self, now: Instant) -> bool {
        let s = lock_unpoisoned(&self.state);
        s.0 == 0 && now.saturating_duration_since(s.1) >= self.budget
    }
}

struct TurnPauseGuard(Arc<TurnClock>);
impl TurnPauseGuard {
    fn enter(clock: Arc<TurnClock>) -> Self {
        clock.pause();
        Self(clock)
    }
}
impl Drop for TurnPauseGuard {
    fn drop(&mut self) {
        self.0.resume();
    }
}

#[derive(Default)]
struct TimerTable {
    next_id: AtomicU32,
    cancelled: Mutex<HashMap<u32, Arc<Notify>>>,
    invocation_cancelled: AtomicBool,
}

impl TimerTable {
    fn register(&self) -> std::result::Result<(u32, Arc<Notify>), &'static str> {
        let mut map = lock_unpoisoned(&self.cancelled);
        if map.len() >= MAX_ACTIVE_TIMERS {
            return Err("maximum active setTimeout timers (32) exceeded");
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        let notify = Arc::new(Notify::new());
        map.insert(id, Arc::clone(&notify));
        Ok((id, notify))
    }
    fn cancel(&self, id: u32) {
        if let Some(n) = lock_unpoisoned(&self.cancelled).remove(&id) {
            n.notify_waiters();
        }
    }
    fn finish(&self, id: u32) {
        lock_unpoisoned(&self.cancelled).remove(&id);
    }
    fn cancel_all(&self) {
        self.invocation_cancelled.store(true, Ordering::Release);
        for (_, n) in lock_unpoisoned(&self.cancelled).drain() {
            n.notify_waiters();
        }
    }
    fn is_aborted(&self, id: u32) -> bool {
        self.invocation_cancelled.load(Ordering::Acquire)
            || !lock_unpoisoned(&self.cancelled).contains_key(&id)
    }
}

#[derive(Clone)]
struct ActiveInvocation {
    invocation_id: String,
    deadline_at: Instant,
    interrupt_flag: Arc<AtomicBool>,
    turn_clock: Arc<TurnClock>,
    timers: Arc<TimerTable>,
    limiter: ReverseRpcLimiter,
}

type PersistentFn = Persistent<Function<'static>>;

struct LoadedExtension {
    observed: Arc<AtomicU8>,
    manifest: ExtensionManifest,
    // Drop persistent JS handle before its owning QuickJS context/runtime.
    dispatcher: PersistentFn,
    context: AsyncContext,
    runtime: AsyncRuntime,
    active_invocation: Arc<Mutex<Option<ActiveInvocation>>>,
}

#[derive(Default)]
struct TestMemoryLimits {
    #[cfg(test)]
    map: HashMap<String, usize>,
}
impl TestMemoryLimits {
    #[cfg(test)]
    fn record(&mut self, id: &str, bytes: usize) {
        self.map.insert(id.to_owned(), bytes);
    }
    #[cfg(not(test))]
    fn record(&mut self, _id: &str, _bytes: usize) {}
}

pub struct ExtensionRegistry {
    memory_limit_override: Option<usize>,
    stack_limit: usize,
    rpc_client: Option<RpcClient>,
    shutdown_flag: Arc<AtomicBool>,
    extensions: HashMap<String, LoadedExtension>,
    memory_limits: TestMemoryLimits,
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
            memory_limits: TestMemoryLimits::default(),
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
        self.memory_limits.map.get(id).copied()
    }
    pub fn observed_hooks(&self, id: &str) -> Option<u8> {
        self.extensions
            .get(id)
            .map(|e| e.observed.load(Ordering::Relaxed))
    }
    pub fn unload_extension(&mut self, id: &str) -> bool {
        self.extensions.remove(id).is_some()
    }

    pub async fn load_extension(
        &mut self,
        manifest: ExtensionManifest,
        bundle: &str,
    ) -> Result<()> {
        manifest.validate()?;
        let settings_json = serde_json::to_string(&manifest.settings)?;
        ensure!(
            bundle.len() <= MAX_BUNDLE_BYTES,
            "bundle exceeds {MAX_BUNDLE_BYTES} bytes"
        );
        let memory_limit = self
            .memory_limit_override
            .unwrap_or_else(|| manifest.heap_limit_bytes());
        let runtime = AsyncRuntime::new().context("creating async QuickJS runtime")?;
        runtime.set_memory_limit(memory_limit).await;
        runtime.set_max_stack_size(self.stack_limit).await;
        let context = AsyncContext::full(&runtime)
            .await
            .context("creating QuickJS context")?;
        let active_invocation: Arc<Mutex<Option<ActiveInvocation>>> = Arc::new(Mutex::new(None));
        let load_dur = Duration::from_millis(DATA_HOOK_TIMEOUT_MS);
        let (timed_out, _) = arm_deadline(
            &runtime,
            Instant::now() + load_dur,
            Arc::new(TurnClock::new(load_dur)),
            self.shutdown_flag.clone(),
        )
        .await;
        let (rpc, active, shutdown, bundle_owned, observed) = (
            self.rpc_client.clone(),
            active_invocation.clone(),
            self.shutdown_flag.clone(),
            bundle.to_owned(),
            Arc::new(AtomicU8::new(0)),
        );
        let eval_res = context
            .with(|ctx| -> Result<PersistentFn> {
                ctx.globals().set("__irori_settings_json", settings_json)?;
                let host_call = make_host_bridge(&ctx, rpc, active.clone(), shutdown.clone())?;
                let (set_t, clr_t) = make_timer_bridge(&ctx, active, shutdown)?;
                eval_prelude_and_bundle(
                    &ctx,
                    host_call,
                    set_t,
                    clr_t,
                    &bundle_owned,
                    observed.clone(),
                )
            })
            .await;
        runtime.set_interrupt_handler(None).await;
        ensure!(
            !self.shutdown_flag.load(Ordering::Acquire),
            "extension host shutting down"
        );
        ensure!(
            !timed_out.load(Ordering::Acquire),
            "extension '{}' timed out during load",
            manifest.id
        );
        let dispatcher = eval_res?;
        let id = manifest.id.clone();
        self.memory_limits.record(&id, memory_limit);
        self.extensions.insert(
            id,
            LoadedExtension {
                observed,
                manifest,
                dispatcher,
                context,
                runtime,
                active_invocation,
            },
        );
        Ok(())
    }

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
            .with_context(|| format!("extension '{id}' not loaded"))?;
        ext.manifest.authorize_hook(hook, requested_slot.as_ref())?;
        let is_ui = matches!(hook, "ui.slot" | "ui.action" | "ui.surface");
        let default_ms = if is_ui {
            UI_HOOK_TIMEOUT_MS
        } else {
            DATA_HOOK_TIMEOUT_MS
        };
        let turn_ms = if is_ui {
            UI_TURN_BUDGET_MS
        } else {
            COMMAND_TURN_BUDGET_MS
        };
        let deadline =
            Duration::from_millis(timeout_ms.unwrap_or(default_ms).min(MAX_HOOK_TIMEOUT_MS));
        let turn_clock = Arc::new(TurnClock::new(Duration::from_millis(turn_ms).min(deadline)));
        let deadline_at = Instant::now() + deadline;
        let payload_json = serde_json::to_string(payload).context("encoding hook payload")?;
        let (timed_out, turn_tripped) = arm_deadline(
            &ext.runtime,
            deadline_at,
            turn_clock.clone(),
            self.shutdown_flag.clone(),
        )
        .await;
        let timers = Arc::new(TimerTable::default());
        let _inv_guard = ActiveInvocationGuard::enter(
            ext.active_invocation.clone(),
            ActiveInvocation {
                invocation_id: invocation_id.unwrap_or("default").to_owned(),
                deadline_at,
                interrupt_flag: timed_out.clone(),
                turn_clock,
                timers: timers.clone(),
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
        let peer_closed = async {
            match &self.rpc_client {
                Some(c) => c.closed().await,
                None => std::future::pending().await,
            }
        };
        let outcome = tokio::select! {
            res = exec_fut => ExecOutcome::Finished(res),
            () = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline_at)) => {
                timed_out.store(true, Ordering::Release);
                ExecOutcome::TimedOut
            }
            () = peer_closed => {
                self.shutdown_flag.store(true, Ordering::Release);
                ExecOutcome::PeerClosed
            }
        };
        timers.cancel_all();
        ext.runtime.set_interrupt_handler(None).await;
        match outcome {
            ExecOutcome::PeerClosed => bail!("extension host stdin closed during hook '{hook}'"),
            ExecOutcome::TimedOut => bail!(
                "extension '{id}' hook '{hook}' exceeded {} ms deadline",
                deadline.as_millis()
            ),
            ExecOutcome::Finished(res) => {
                ensure!(
                    !self.shutdown_flag.load(Ordering::Acquire),
                    "shutting down during '{hook}'"
                );
                ensure!(
                    !turn_tripped.load(Ordering::Acquire),
                    "extension '{id}' hook '{hook}' exceeded {turn_ms} ms turn budget"
                );
                ensure!(
                    !timed_out.load(Ordering::Acquire),
                    "extension '{id}' hook '{hook}' exceeded {} ms deadline",
                    deadline.as_millis()
                );
                let raw_json = match res {
                    Ok(Ok(s)) => s,
                    Ok(Err(e)) => return Err(e),
                    Err(job_err) => {
                        let msg = ext
                            .context
                            .with(|ctx| match job_err.into_value(&ctx) {
                                Ok(v) => v
                                    .as_exception()
                                    .and_then(|e| e.message())
                                    .unwrap_or_else(|| "JS async job error".into()),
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
    timers: Arc<TimerTable>,
}
impl ActiveInvocationGuard {
    fn enter(slot: Arc<Mutex<Option<ActiveInvocation>>>, inv: ActiveInvocation) -> Self {
        let timers = inv.timers.clone();
        *lock_unpoisoned(&slot) = Some(inv);
        Self { slot, timers }
    }
}
impl Drop for ActiveInvocationGuard {
    fn drop(&mut self) {
        self.timers.cancel_all();
        *lock_unpoisoned(&self.slot) = None;
    }
}

fn make_timer_bridge<'js>(
    ctx: &Ctx<'js>,
    active_invocation: Arc<Mutex<Option<ActiveInvocation>>>,
    shutdown_flag: Arc<AtomicBool>,
) -> Result<(Function<'js>, Function<'js>)> {
    let active_set = active_invocation.clone();
    let set_timeout = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, callback: Function<'js>, delay_ms: u64| -> rquickjs::Result<u32> {
            let inv = lock_unpoisoned(&active_set).clone().ok_or_else(|| {
                Exception::throw_message(&ctx, "setTimeout is only permitted during hook execution")
            })?;
            let (id, cancel) = inv.timers.register().map_err(|m| Exception::throw_range(&ctx, m))?;
            let delay = Duration::from_millis(delay_ms.max(MIN_TIMER_DELAY_MS));
            let shutdown = shutdown_flag.clone();
            ctx.spawn(async move {
                let _pause = TurnPauseGuard::enter(inv.turn_clock.clone());
                tokio::select! { biased; () = cancel.notified() => {}, () = tokio::time::sleep(delay) => {} }
                drop(_pause);
                let aborted = shutdown.load(Ordering::Acquire)
                    || inv.interrupt_flag.load(Ordering::Acquire)
                    || inv.timers.is_aborted(id);
                inv.timers.finish(id);
                if !aborted && let Err(e) = callback.call::<_, ()>(()) {
                    tracing::debug!("setTimeout callback failed: {e}");
                }
            });
            Ok(id)
        },
    )
    .map_err(|e| format_js_error(ctx, e))?;
    let clear_timeout = Function::new(ctx.clone(), move |id: u32| {
        if let Some(inv) = lock_unpoisoned(&active_invocation).clone() {
            inv.timers.cancel(id);
        }
    })
    .map_err(|e| format_js_error(ctx, e))?;
    Ok((set_timeout, clear_timeout))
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
            let (rpc, active, shutdown, ctx_c) = (
                rpc_client.clone(),
                active_invocation.clone(),
                shutdown_flag.clone(),
                ctx.clone(),
            );
            ctx.spawn(async move {
                match perform_reverse_rpc(rpc, active, shutdown, method, params_json).await {
                    Ok(s) => {
                        if let Err(e) = resolve.call::<_, ()>((s,)) {
                            tracing::debug!("resolve hostCall failed: {e}");
                        }
                    }
                    Err(msg) => {
                        let ev = Exception::from_message(ctx_c.clone(), &msg)
                            .map(rquickjs::Exception::into_value)
                            .unwrap_or_else(|_| rquickjs::Value::new_null(ctx_c.clone()));
                        if let Err(e) = reject.call::<_, ()>((ev,)) {
                            tracing::debug!("reject hostCall failed: {e}");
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
        return Err("extension host is shutting down".into());
    }
    let client = rpc_client.ok_or_else(|| "host reverse-RPC transport not connected".to_owned())?;
    let inv = lock_unpoisoned(&active_invocation)
        .clone()
        .ok_or_else(|| "host reverse-RPC calls only permitted during hook execution".to_owned())?;
    if inv.interrupt_flag.load(Ordering::Acquire) {
        return Err("execution interrupted".into());
    }
    let _permit = inv
        .limiter
        .try_acquire(Some(&inv.invocation_id))
        .map_err(|e| e.to_string())?;
    let remaining = inv.deadline_at.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        inv.interrupt_flag.store(true, Ordering::Release);
        return Err("execution deadline exceeded before reverse-RPC".into());
    }
    let mut params: Value =
        serde_json::from_str(&params_json).map_err(|e| format!("invalid params: {e}"))?;
    let obj = params
        .as_object_mut()
        .ok_or_else(|| "reverse-RPC params must be a JSON object".to_owned())?;
    obj.insert(
        "_invocation_id".into(),
        Value::String(inv.invocation_id.clone()),
    );
    let _pause = TurnPauseGuard::enter(inv.turn_clock.clone());
    let val = client
        .call(&method, params, remaining)
        .await
        .map_err(|e| e.to_string())?;
    serde_json::to_string(&val).map_err(|e| format!("encoding result: {e}"))
}

fn eval_prelude_and_bundle<'js>(
    ctx: &Ctx<'js>,
    host_call: Function<'js>,
    set_timeout: Function<'js>,
    clear_timeout: Function<'js>,
    bundle: &str,
    observed: Arc<AtomicU8>,
) -> Result<PersistentFn> {
    let init: Function<'js> = ctx.eval(PRELUDE_JS).map_err(|e| format_js_error(ctx, e))?;
    let record = Function::new(ctx.clone(), move |name: rquickjs::String<'js>| {
        if let Ok(n) = name.to_string() {
            observed.fetch_or(
                irori_helper_ipc::extension_events::observed_hook_bit(&n),
                Ordering::Relaxed,
            );
        }
    })
    .map_err(|e| format_js_error(ctx, e))?;
    let dispatch: Function<'js> = init
        .call((host_call, record, set_timeout, clear_timeout))
        .map_err(|e| format_js_error(ctx, e))?;
    let persistent = Persistent::save(ctx, dispatch);
    ctx.eval::<(), _>(bundle)
        .map_err(|e| format_js_error(ctx, e))?;
    Ok(persistent)
}

async fn arm_deadline(
    runtime: &AsyncRuntime,
    deadline: Instant,
    turn_clock: Arc<TurnClock>,
    shutdown_flag: Arc<AtomicBool>,
) -> (Arc<AtomicBool>, Arc<AtomicBool>) {
    let (tripped, turn_tripped) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let (t_cb, tc_cb) = (tripped.clone(), turn_tripped.clone());
    runtime
        .set_interrupt_handler(Some(Box::new(move || {
            let now = Instant::now();
            if shutdown_flag.load(Ordering::Acquire)
                || t_cb.load(Ordering::Acquire)
                || now >= deadline
            {
                t_cb.store(true, Ordering::Release);
                return true;
            }
            if turn_clock.exceeded(now) {
                tc_cb.store(true, Ordering::Release);
                t_cb.store(true, Ordering::Release);
                return true;
            }
            false
        })))
        .await;
    (tripped, turn_tripped)
}

fn format_js_error(ctx: &Ctx<'_>, err: rquickjs::Error) -> anyhow::Error {
    if matches!(err, rquickjs::Error::Exception)
        && let Some(exc) = ctx.catch().as_exception()
    {
        return anyhow!("{}", exc.message().unwrap_or_else(|| "JS exception".into()));
    }
    anyhow!("QuickJS error: {err}")
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod tests;
