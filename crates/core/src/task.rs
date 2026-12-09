//! Type-erased Tokio task and blocking-pool spawners.
//!
//! Calling `tokio::spawn` or `tokio::task::spawn_blocking` directly with
//! hundreds of distinct future/closure types monomorphizes an entire
//! `tokio::runtime::task::Harness<F, S>` suite (and its vtable relocations in
//! `.data.rel.ro`/`.rela.dyn`) at every call site. Boxing the erased `()` work
//! unit once before entering `Handle::spawn` / `Handle::spawn_blocking` keeps
//! the binary to a single Tokio task harness per pool while preserving result
//! delivery, panic propagation, and `abort()` cancellation.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use parking_lot::Mutex;
use tokio::runtime::Handle;
use tokio::task::{AbortHandle, JoinError, JoinHandle};

/// Heap-allocated, type-erased future returning `T`.
pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// Error returned when awaiting a [`TaskHandle`] whose underlying Tokio task
/// panicked or was cancelled.
#[derive(Debug, thiserror::Error)]
pub enum TaskJoinError {
    /// The underlying Tokio task panicked or was cancelled.
    #[error(transparent)]
    Join(#[from] JoinError),
    /// The underlying task finished without storing a result (unreachable under
    /// normal polling, returned defensively to avoid panicking).
    #[error("task completed without producing a result")]
    MissingResult,
}

impl TaskJoinError {
    /// Whether the underlying task was cancelled (e.g. via [`TaskHandle::abort`]).
    pub fn is_cancelled(&self) -> bool {
        matches!(self, Self::Join(e) if e.is_cancelled())
    }

    /// Whether the underlying task terminated with a panic.
    pub fn is_panic(&self) -> bool {
        matches!(self, Self::Join(e) if e.is_panic())
    }
}

/// Awaiting handle for a type-erased Tokio task returning `T`.
///
/// Mirrors the common surface of [`tokio::task::JoinHandle`] (`.await`,
/// `.abort()`, `.is_finished()`, `.abort_handle()`) without monomorphizing
/// Tokio's internal task harness on `F` or `T`.
#[derive(Debug)]
pub struct TaskHandle<T> {
    slot: Arc<Mutex<Option<T>>>,
    handle: JoinHandle<()>,
}

impl<T> TaskHandle<T> {
    /// Abort the underlying Tokio task.
    pub fn abort(&self) {
        self.handle.abort();
    }

    /// Whether the underlying task has finished executing.
    pub fn is_finished(&self) -> bool {
        self.handle.is_finished()
    }

    /// Return an [`AbortHandle`] that cancels the underlying task.
    pub fn abort_handle(&self) -> AbortHandle {
        self.handle.abort_handle()
    }
}

impl<T> Future for TaskHandle<T> {
    type Output = Result<T, TaskJoinError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match Pin::new(&mut self.handle).poll(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(err)) => Poll::Ready(Err(TaskJoinError::Join(err))),
            Poll::Ready(Ok(())) => {
                let res = self.slot.lock().take().ok_or(TaskJoinError::MissingResult);
                Poll::Ready(res)
            }
        }
    }
}

/// Spawn a type-erased `()` future on `handle` through a single non-generic
/// `tokio::runtime::Handle::spawn` instantiation.
#[inline(never)]
pub fn spawn_erased_on(handle: &Handle, fut: BoxFuture<()>) -> JoinHandle<()> {
    handle.spawn(fut)
}

/// Spawn a type-erased `()` future on the current Tokio runtime.
#[inline(never)]
pub fn spawn_erased(fut: BoxFuture<()>) -> JoinHandle<()> {
    spawn_erased_on(&Handle::current(), fut)
}

/// Spawn a type-erased `()` blocking closure on `handle` through a single
/// non-generic `tokio::runtime::Handle::spawn_blocking` instantiation.
#[inline(never)]
pub fn spawn_blocking_erased_on(
    handle: &Handle,
    f: Box<dyn FnOnce() + Send + 'static>,
) -> JoinHandle<()> {
    handle.spawn_blocking(f)
}

/// Spawn a type-erased `()` blocking closure on the current Tokio runtime.
#[inline(never)]
pub fn spawn_blocking_erased(f: Box<dyn FnOnce() + Send + 'static>) -> JoinHandle<()> {
    spawn_blocking_erased_on(&Handle::current(), f)
}

/// Spawn an async future on `handle`, erasing its concrete type before calling
/// Tokio so all callers share one task harness.
pub fn spawn_on<F>(handle: &Handle, fut: F) -> TaskHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    let slot: Arc<Mutex<Option<F::Output>>> = Arc::new(Mutex::new(None));
    let out = Arc::clone(&slot);
    let join = spawn_erased_on(
        handle,
        Box::pin(async move {
            let val = fut.await;
            *out.lock() = Some(val);
        }),
    );
    TaskHandle { slot, handle: join }
}

/// Spawn an async future on the current Tokio runtime via [`spawn_on`].
pub fn spawn<F>(fut: F) -> TaskHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    spawn_on(&Handle::current(), fut)
}

/// Run a blocking closure on `handle`'s blocking pool, erasing its concrete
/// type before calling Tokio so all callers share one blocking task harness.
pub fn spawn_blocking_on<F, R>(handle: &Handle, f: F) -> TaskHandle<R>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    let slot: Arc<Mutex<Option<R>>> = Arc::new(Mutex::new(None));
    let out = Arc::clone(&slot);
    let join = spawn_blocking_erased_on(
        handle,
        Box::new(move || {
            let val = f();
            *out.lock() = Some(val);
        }),
    );
    TaskHandle { slot, handle: join }
}

/// Run a blocking closure on the current Tokio runtime's blocking pool via
/// [`spawn_blocking_on`].
pub fn spawn_blocking<F, R>(f: F) -> TaskHandle<R>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    spawn_blocking_on(&Handle::current(), f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[tokio::test]
    async fn spawn_returns_value() {
        let handle = spawn(async { 40 + 2 });
        assert_eq!(handle.await.unwrap(), 42);
    }

    #[tokio::test]
    async fn spawn_blocking_returns_value() {
        let handle = spawn_blocking(|| String::from("ok"));
        assert_eq!(handle.await.unwrap(), "ok");
    }

    #[tokio::test]
    async fn spawn_propagates_panic() {
        let handle = spawn(async {
            panic!("boom");
        });
        let err = handle.await.unwrap_err();
        assert!(err.is_panic());
        assert!(!err.is_cancelled());
    }

    #[tokio::test]
    async fn spawn_blocking_propagates_panic() {
        let handle = spawn_blocking(|| -> i32 {
            panic!("blocking boom");
        });
        let err = handle.await.unwrap_err();
        assert!(err.is_panic());
    }

    #[tokio::test]
    async fn abort_cancels_pending_task() {
        let handle = spawn(async {
            std::future::pending::<()>().await;
        });
        handle.abort();
        let err = handle.await.unwrap_err();
        assert!(err.is_cancelled());
        assert!(!err.is_panic());
    }

    #[tokio::test]
    async fn erased_helpers_run_on_current_handle() {
        let ran_async = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran_async);
        spawn_erased(Box::pin(async move {
            flag.store(true, Ordering::SeqCst);
        }))
        .await
        .unwrap();
        assert!(ran_async.load(Ordering::SeqCst));

        let ran_blocking = Arc::new(AtomicBool::new(false));
        let bflag = Arc::clone(&ran_blocking);
        spawn_blocking_erased(Box::new(move || {
            bflag.store(true, Ordering::SeqCst);
        }))
        .await
        .unwrap();
        assert!(ran_blocking.load(Ordering::SeqCst));
    }
}
