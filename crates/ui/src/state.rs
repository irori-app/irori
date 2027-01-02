//! Access to the backend from GPUI code, and the bridge from backend futures
//! (Tokio) to GPUI tasks.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use anyhow::{Result, anyhow};
use gpui_kit::{App, Global};
use irori_core::task::TaskJoinError;
use irori_services::Backend;
use parking_lot::Mutex;
use tokio::sync::mpsc::{self, UnboundedSender};
use tokio::task::JoinHandle;

type SerializedFuture = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

fn spawn_serialized_queue(rt: &tokio::runtime::Handle) -> UnboundedSender<SerializedFuture> {
    let (tx, mut rx) = mpsc::unbounded_channel::<SerializedFuture>();
    drop(irori_core::task::spawn_erased_on(
        rt,
        Box::pin(async move {
            while let Some(fut) = rx.recv().await {
                fut.await;
            }
        }),
    ));
    tx
}

/// The backend handle, installed once at startup.
pub struct AppState {
    backend: Backend,
    mutation_tx: UnboundedSender<SerializedFuture>,
}

impl Global for AppState {}

impl AppState {
    pub fn install(backend: Backend, cx: &mut App) {
        let mutation_tx = spawn_serialized_queue(backend.runtime().handle());
        cx.set_global(AppState {
            backend,
            mutation_tx,
        });
    }
}

/// The backend. Panics if called before [`crate::init`].
pub fn backend(cx: &App) -> Backend {
    cx.global::<AppState>().backend.clone()
}

/// The backend, where one is installed (tests of themes run without).
pub fn try_backend(cx: &App) -> Option<Backend> {
    cx.try_global::<AppState>().map(|s| s.backend.clone())
}

/// A lightweight handle to a backend Tokio task spawned via [`run`] or
/// [`run_infallible`], or an already-resolved value from [`BackendTask::ready`].
///
/// Polls the underlying Tokio [`JoinHandle`] directly from GPUI's foreground
/// executor without allocating an intermediate GPUI background-executor task.
/// Dropping a `BackendTask` detaches the underlying Tokio task without aborting
/// it, preserving the non-aborting drop behavior of the previous GPUI wrapper.
#[must_use = "backend tasks should be awaited or detached"]
pub struct BackendTask<T>(BackendTaskState<T>);

enum BackendTaskState<T> {
    Ready(Option<T>),
    Running {
        slot: Arc<Mutex<Option<T>>>,
        join: JoinHandle<()>,
        on_join_error: fn(TaskJoinError) -> T,
    },
}

impl<T> Unpin for BackendTask<T> {}

impl<T> fmt::Debug for BackendTask<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            BackendTaskState::Ready(_) => f.write_str("BackendTask::Ready"),
            BackendTaskState::Running { .. } => f.write_str("BackendTask::Running"),
        }
    }
}

impl<T> BackendTask<T> {
    /// Create a task that immediately resolves to `val` on its first poll.
    pub fn ready(val: T) -> Self {
        Self(BackendTaskState::Ready(Some(val)))
    }

    /// Detach the task so it keeps running to completion on the backend
    /// runtime without being awaited.
    pub fn detach(self) {}

    /// Abort the underlying Tokio task if it is still running.
    pub fn abort(&self) {
        if let BackendTaskState::Running { join, .. } = &self.0 {
            join.abort();
        }
    }

    /// Wrap this task so dropping it aborts the underlying Tokio task
    /// immediately (unlike a bare [`BackendTask`], which detaches on drop).
    pub fn abort_on_drop(self) -> AbortOnDrop<T> {
        AbortOnDrop(self)
    }

    /// Whether the task has finished executing.
    pub fn is_finished(&self) -> bool {
        match &self.0 {
            BackendTaskState::Ready(_) => true,
            BackendTaskState::Running { join, .. } => join.is_finished(),
        }
    }
}

/// A [`BackendTask`] wrapper that aborts the underlying Tokio task when
/// dropped (for example when focus moves away from a game or article).
#[must_use = "abort-on-drop tasks should be awaited"]
pub struct AbortOnDrop<T>(BackendTask<T>);

impl<T> Unpin for AbortOnDrop<T> {}

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl<T> Future for AbortOnDrop<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        Pin::new(&mut self.get_mut().0).poll(cx)
    }
}

/// Release a retired [`gpui_kit::RenderImage`] from `window`'s GPU atlas when
/// available, falling back to a global drop if the window is already gone.
pub fn drop_render_image(
    image: Arc<gpui_kit::RenderImage>,
    window: Option<gpui_kit::AnyWindowHandle>,
    cx: &mut gpui_kit::App,
) {
    if let Some(handle) = window {
        let img = image.clone();
        if handle
            .update(cx, |_, win, cx| cx.drop_image(img, Some(win)))
            .is_ok()
        {
            return;
        }
    }
    cx.drop_image(image, None);
}

#[inline(never)]
fn poll_join(
    join: &mut JoinHandle<()>,
    cx: &mut Context<'_>,
) -> Poll<std::result::Result<(), TaskJoinError>> {
    match Pin::new(join).poll(cx) {
        Poll::Pending => Poll::Pending,
        Poll::Ready(Ok(())) => Poll::Ready(Ok(())),
        Poll::Ready(Err(err)) => Poll::Ready(Err(TaskJoinError::Join(err))),
    }
}

#[inline(never)]
fn format_task_failed(err: TaskJoinError) -> anyhow::Error {
    anyhow!("task failed: {err}")
}

fn join_err_result<T>(err: TaskJoinError) -> Result<T> {
    Err(format_task_failed(err))
}

fn join_err_none<T>(_err: TaskJoinError) -> Option<T> {
    None
}

impl<T> Future for BackendTask<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        let state = &mut self.get_mut().0;
        match state {
            BackendTaskState::Ready(slot) => match slot.take() {
                Some(val) => Poll::Ready(val),
                None => Poll::Pending,
            },
            BackendTaskState::Running {
                slot,
                join,
                on_join_error,
            } => match poll_join(join, cx) {
                Poll::Pending => Poll::Pending,
                Poll::Ready(res) => {
                    let val = match res {
                        Ok(()) => match slot.lock().take() {
                            Some(val) => val,
                            None => on_join_error(TaskJoinError::MissingResult),
                        },
                        Err(err) => on_join_error(err),
                    };
                    *state = BackendTaskState::Ready(None);
                    Poll::Ready(val)
                }
            },
        }
    }
}

fn run_on<T, F>(rt: &tokio::runtime::Handle, fut: F) -> BackendTask<Result<T>>
where
    F: Future<Output = Result<T>> + Send + 'static,
    T: Send + 'static,
{
    let slot: Arc<Mutex<Option<Result<T>>>> = Arc::new(Mutex::new(None));
    let out = Arc::clone(&slot);
    let join = irori_core::task::spawn_erased_on(
        rt,
        Box::pin(async move {
            let val = fut.await;
            *out.lock() = Some(val);
        }),
    );
    BackendTask(BackendTaskState::Running {
        slot,
        join,
        on_join_error: join_err_result,
    })
}

fn run_infallible_on<T, F>(rt: &tokio::runtime::Handle, fut: F) -> BackendTask<Option<T>>
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let slot: Arc<Mutex<Option<Option<T>>>> = Arc::new(Mutex::new(None));
    let out = Arc::clone(&slot);
    let join = irori_core::task::spawn_erased_on(
        rt,
        Box::pin(async move {
            let val = fut.await;
            *out.lock() = Some(Some(val));
        }),
    );
    BackendTask(BackendTaskState::Running {
        slot,
        join,
        on_join_error: join_err_none,
    })
}

/// Run a backend future on the backend runtime and get a handle resolving to
/// its result. Await it from `cx.spawn`/`cx.spawn_in`, or call `.detach()`.
pub fn run<T, F>(cx: &App, fut: F) -> BackendTask<Result<T>>
where
    F: Future<Output = Result<T>> + Send + 'static,
    T: Send + 'static,
{
    run_on(backend(cx).runtime().handle(), fut)
}

/// Like [`run`] for infallible futures.
pub fn run_infallible<T, F>(cx: &App, fut: F) -> BackendTask<Option<T>>
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    run_infallible_on(backend(cx).runtime().handle(), fut)
}

/// Enqueue a backend future to run in strict FIFO order on the backend
/// runtime.
///
/// Use for UI-initiated state and settings mutations (such as rapid slider
/// steps, cancel-after-step, or drag-reorder followed by reset) where detached
/// concurrent tasks could otherwise complete out of order and overwrite newer
/// state with stale values.
pub fn enqueue<F>(cx: &App, fut: F)
where
    F: Future<Output = ()> + Send + 'static,
{
    let state = cx.global::<AppState>();
    if state.mutation_tx.send(Box::pin(fut)).is_err() {
        tracing::warn!("failed to enqueue serialized backend task: worker stopped");
    }
}

/// Run a synchronous backend mutation in strict FIFO order on the backend's
/// blocking pool, never on the GPUI thread.
pub fn enqueue_blocking(cx: &App, f: impl FnOnce(&Backend) + Send + 'static) {
    let b = backend(cx);
    let worker = b.clone();
    enqueue(cx, async move {
        if let Err(err) = b.spawn_blocking(move || f(&worker)).await {
            tracing::warn!("serialized blocking backend task failed: {err}");
        }
    });
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;

/// Delivery stays bound to the original editor even if another dialog has replaced it.
pub fn complete_in<V: 'static, T: 'static>(
    w: &mut gpui_kit::Window,
    cx: &mut gpui_kit::Context<V>,
    pending: impl Future<Output = T> + 'static,
    accept: impl FnOnce(&mut V, T, &mut gpui_kit::Window, &mut gpui_kit::Context<V>) + 'static,
) {
    cx.spawn_in(w, async move |this, cx| {
        let result = pending.await;
        if let Err(err) = this.update_in(cx, move |view, w, cx| accept(view, result, w, cx)) {
            tracing::debug!("Dialog closed: {err:#}");
        }
    })
    .detach();
}
