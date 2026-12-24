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
