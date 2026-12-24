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
