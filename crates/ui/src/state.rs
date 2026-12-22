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
pub(crate) fn try_backend(cx: &App) -> Option<Backend> {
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

    /// Whether the task has finished executing.
    pub fn is_finished(&self) -> bool {
        match &self.0 {
            BackendTaskState::Ready(_) => true,
            BackendTaskState::Running { join, .. } => join.is_finished(),
        }
    }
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
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use super::*;

    fn test_runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("build test tokio runtime")
    }

    #[test]
    fn ready_resolves_once_and_does_not_panic_on_repoll() {
        let mut task = BackendTask::ready(42usize);
        assert!(task.is_finished());

        let waker = futures::task::noop_waker();
        let mut cx = Context::from_waker(&waker);
        assert_eq!(Pin::new(&mut task).poll(&mut cx), Poll::Ready(42));
        assert_eq!(Pin::new(&mut task).poll(&mut cx), Poll::Pending);
    }

    #[test]
    fn run_resolves_ok_err_and_panic_without_tokio_context() {
        let rt = test_runtime();
        assert!(tokio::runtime::Handle::try_current().is_err());

        let ok_task = run_on(rt.handle(), async { Ok(7i32) });
        assert_eq!(futures::executor::block_on(ok_task).unwrap(), 7);

        let err_task = run_on(rt.handle(), async { Err::<i32, _>(anyhow!("boom")) });
        let err = futures::executor::block_on(err_task).unwrap_err();
        assert!(err.to_string().contains("boom"), "got: {err}");

        let panic_task = run_on(rt.handle(), async {
            panic!("backend panic");
            #[allow(
                unreachable_code,
                reason = "branch kept for platform/control-flow exhaustiveness"
            )]
            Ok::<(), anyhow::Error>(())
        });
        let panic_err = futures::executor::block_on(panic_task).unwrap_err();
        assert!(
            panic_err.to_string().starts_with("task failed:"),
            "got: {panic_err}"
        );
    }

    #[test]
    fn run_infallible_resolves_some_and_none_on_panic() {
        let rt = test_runtime();
        let ok_task = run_infallible_on(rt.handle(), async { "ready".to_string() });
        assert_eq!(
            futures::executor::block_on(ok_task).as_deref(),
            Some("ready")
        );

        let panic_task = run_infallible_on(rt.handle(), async {
            panic!("infallible panic");
            #[allow(
                unreachable_code,
                reason = "branch kept for platform/control-flow exhaustiveness"
            )]
            123u32
        });
        assert_eq!(futures::executor::block_on(panic_task), None);
    }

    #[test]
    fn drop_and_detach_preserve_non_aborting_tokio_task() {
        let rt = test_runtime();

        // 1. Dropping BackendTask must NOT abort the Tokio task.
        let (gate_tx, gate_rx) = tokio::sync::oneshot::channel::<()>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let ran = Arc::new(AtomicBool::new(false));
        let ran_flag = Arc::clone(&ran);
        let task = run_on(rt.handle(), async move {
            let _ = gate_rx.await;
            ran_flag.store(true, Ordering::SeqCst);
            let _ = done_tx.send(());
            Ok(())
        });
        drop(task);
        gate_tx.send(()).expect("release drop gate");
        done_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("dropped BackendTask should still run to completion on Tokio");
        assert!(ran.load(Ordering::SeqCst));

        // 2. Detaching BackendTask must also let the Tokio task finish.
        let (gate_tx, gate_rx) = tokio::sync::oneshot::channel::<()>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let ran_detached = Arc::new(AtomicBool::new(false));
        let ran_flag = Arc::clone(&ran_detached);
        run_infallible_on(rt.handle(), async move {
            let _ = gate_rx.await;
            ran_flag.store(true, Ordering::SeqCst);
            let _ = done_tx.send(());
        })
        .detach();
        gate_tx.send(()).expect("release detach gate");
        done_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("detached BackendTask should still run to completion on Tokio");
        assert!(ran_detached.load(Ordering::SeqCst));
    }

    #[test]
    fn abort_cancels_running_task() {
        let rt = test_runtime();

        let task = run_on(rt.handle(), async {
            std::future::pending::<Result<()>>().await
        });
        task.abort();
        let err = futures::executor::block_on(task).unwrap_err();
        assert!(err.to_string().starts_with("task failed:"), "got: {err}");

        let inf = run_infallible_on(rt.handle(), async { std::future::pending::<()>().await });
        inf.abort();
        assert_eq!(futures::executor::block_on(inf), None);
    }

    #[gpui_kit::test]
    async fn gpui_foreground_executor_polls_backend_task_to_completion(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.background_executor.allow_parking();
        let rt = test_runtime();
        let (gate_tx, gate_rx) = tokio::sync::oneshot::channel::<i32>();
        let backend_task = run_on(rt.handle(), async move {
            Ok(gate_rx.await.unwrap_or_default() + 1)
        });

        let fg = cx.spawn(async move |_| backend_task.await);

        // First poll registers GPUI's foreground waker on the Tokio JoinHandle.
        cx.run_until_parked();

        // Completing the Tokio future wakes GPUI's foreground executor directly.
        gate_tx.send(41).expect("send value");
        let value = fg.await.expect("backend task ok");
        assert_eq!(value, 42);
    }

    #[test]
    fn enqueue_preserves_fifo_order_despite_slower_earlier_tasks() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(3)
            .enable_all()
            .build()
            .expect("build multi-threaded test runtime");
        let tx = spawn_serialized_queue(rt.handle());
        let log = Arc::new(Mutex::new(Vec::<u32>::new()));
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();

        for (id, delay_ms) in [(1u32, 40u64), (2, 15), (3, 0)] {
            let log = Arc::clone(&log);
            let done_tx = (id == 3).then(|| done_tx.clone());
            tx.send(Box::pin(async move {
                if delay_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                }
                log.lock().push(id);
                if let Some(done) = done_tx {
                    let _ = done.send(());
                }
            }))
            .expect("enqueue serialized job");
        }

        done_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("serialized queue finished all jobs");
        assert_eq!(*log.lock(), vec![1, 2, 3]);
    }
}
