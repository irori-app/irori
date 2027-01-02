use super::*;
use crate::{DownloadItem, DownloadKind, DownloadState};
use irori_core::{GameId, GameInfo, Runner, UpdateRequest};
use irori_extensions::WorkerKey;
use serde_json::json;
use std::sync::Arc;

fn request() -> ReverseRpcContext {
    ReverseRpcContext {
        key: WorkerKey::default_slot("community.queue"),
        manifest: serde_json::from_value(json!({
            "manifest_version":1,"id":"community.queue","entry":"index.js",
            "version":"1.0.0","name":"Queue","api_version":"1",
            "permissions":{"library_read":true,"downloads_read":true}
        }))
        .unwrap(),
    }
}

fn queued(app: &str) -> DownloadItem {
    DownloadItem {
        id: GameId::new(Runner::Steam, app),
        title: "secret".into(),
        kind: DownloadKind::Update(UpdateRequest::default()),
        state: DownloadState::Queued,
        added_at: 0,
        started_at: None,
        finished_at: None,
        download_size: 1024,
        error: Some("secret".into()),
        progress: None,
    }
}

#[test]
fn only_visible_items_and_granted_queue_operations_are_available() {
    crate::tests::isolate_paths();
    let b = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    assert!(
        b.runtime()
            .block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(3)))
    );
    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: "42".into(),
            title: "secret".into(),
            ..Default::default()
        }
        .finalize(),
    );
    *b.library.write() = Arc::new(crate::LibrarySnapshot::new(
        1,
        crate::copies::Grouped {
            entries: vec![game],
            ..Default::default()
        },
        Default::default(),
    ));
    {
        let mut q = b.downloads.lock();
        q.active = vec![queued("42"), queued("123")];
        q.paused = false;
        // Simulate a running transfer so a real queue worker can never
        // try to launch our synthetic entry, even in a loaded test suite.
        q.running = Some(crate::downloads::Running {
            id: GameId::new(Runner::Steam, "42"),
            cancel: irori_core::CancellationToken::new(),
            stop: None,
            done: tokio::sync::watch::channel(false).0,
        });
    }
    // Without library_read, downloads.list works and omits titles.
    let mut ctx = request();
    ctx.manifest.permissions.library_read = false;
    let rt = b.runtime();
    let args = json!({});
    let state = rt
        .block_on(dispatch(
            b.clone(),
            ctx.clone(),
            "host.downloads.list",
            args.clone(),
        ))
        .unwrap();
    assert_eq!(
        state["items"],
        json!([{"key":"steam:42","kind":"update","state":"queued","download_size":1024}])
    );
    assert!(!state.to_string().contains("secret"));

    // With legacy library_read: true, sanitized titles are included for visible games.
    ctx.manifest.permissions.library_read = true;
    let with_titles = rt
        .block_on(dispatch(
            b.clone(),
            ctx.clone(),
            "host.downloads.list",
            args.clone(),
        ))
        .unwrap();
    assert_eq!(with_titles["items"][0]["title"], "secret");
    let pause = "host.downloads.pause";
    assert!(
        rt.block_on(dispatch(b.clone(), ctx.clone(), pause, args.clone()))
            .is_err()
    );
    ctx.manifest.permissions.downloads_control = true;
    assert!(
        rt.block_on(dispatch(b.clone(), ctx.clone(), pause, args.clone()))
            .is_err()
    );
    b.downloads.lock().active.truncate(1);
    assert!(
        rt.block_on(dispatch(b.clone(), ctx.clone(), pause, json!({"all":true})))
            .is_err()
    );
    assert!(
        rt.block_on(dispatch(
            b.clone(),
            ctx.clone(),
            "host.downloads.cancel",
            args.clone()
        ))
        .is_err()
    );
    assert!(!b.downloads.lock().paused);
    let changed = rt
        .block_on(dispatch(b.clone(), ctx.clone(), pause, args.clone()))
        .unwrap();
    assert_eq!(changed, json!({"paused":true,"changed":true}));
    assert!(b.downloads.lock().paused);
    let again = rt
        .block_on(dispatch(b.clone(), ctx.clone(), pause, args.clone()))
        .unwrap();
    assert_eq!(again["changed"], false);
    let resume = "host.downloads.resume";
    b.online.store(false, std::sync::atomic::Ordering::Relaxed);
    assert!(
        rt.block_on(dispatch(b.clone(), ctx.clone(), resume, args.clone()))
            .is_err()
    );
    assert!(b.downloads.lock().paused);
    b.online.store(true, std::sync::atomic::Ordering::Relaxed);
    let resumed = rt
        .block_on(dispatch(b.clone(), ctx.clone(), resume, args.clone()))
        .unwrap();
    assert_eq!(resumed, json!({"paused":false,"changed":true}));
    assert!(!b.downloads.lock().paused);
    // Without library_read, downloads_control still works; hidden games stay hidden from list
    // without causing pause/resume to refuse and leak their existence.
    ctx.key = WorkerKey::default_slot("community.queue.hidden");
    ctx.manifest.id = "community.queue.hidden".into();
    ctx.manifest.permissions.library_read = false;
    b.userdata.update(None, |d| {
        d.hidden.insert("steam:42".into());
    });
    let hidden_list = rt
        .block_on(dispatch(
            b.clone(),
            ctx.clone(),
            "host.downloads.list",
            args.clone(),
        ))
        .unwrap();
    assert_eq!(hidden_list["items"], json!([]));
    assert!(hidden_list["current"].is_null());
    let paused_hidden = rt
        .block_on(dispatch(b.clone(), ctx.clone(), pause, args.clone()))
        .unwrap();
    assert_eq!(paused_hidden, json!({"paused":true,"changed":true}));
    let resumed_hidden = rt.block_on(dispatch(b.clone(), ctx, resume, args)).unwrap();
    assert_eq!(resumed_hidden, json!({"paused":false,"changed":true}));
    b.userdata.update(None, |d| {
        d.hidden.remove("steam:42");
    });
    let mut q = b.downloads.lock();
    q.active.clear();
    q.running = None;
    q.paused = false;
    q.save();
}

#[test]
fn own_pause_auto_resumes_on_disable_and_enforces_6_per_min_cap() {
    crate::tests::isolate_paths();
    let b = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    assert!(
        b.runtime()
            .block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(3)))
    );
    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: "77".into(),
            title: "Visible".into(),
            ..Default::default()
        }
        .finalize(),
    );
    *b.library.write() = Arc::new(crate::LibrarySnapshot::new(
        1,
        crate::copies::Grouped {
            entries: vec![game],
            ..Default::default()
        },
        Default::default(),
    ));
    {
        let mut q = b.downloads.lock();
        q.active = vec![queued("77")];
        q.paused = false;
        q.running = Some(crate::downloads::Running {
            id: GameId::new(Runner::Steam, "77"),
            cancel: irori_core::CancellationToken::new(),
            stop: None,
            done: tokio::sync::watch::channel(false).0,
        });
    }
    let mut ctx = request();
    ctx.manifest.permissions.downloads_control = true;
    let rt = b.runtime();
    let p = rt
        .block_on(dispatch(
            b.clone(),
            ctx.clone(),
            "host.downloads.pause",
            json!({}),
        ))
        .unwrap();
    assert_eq!(p["paused"], true);
    let list = rt
        .block_on(dispatch(
            b.clone(),
            ctx.clone(),
            "host.downloads.list",
            json!({}),
        ))
        .unwrap();
    assert_eq!(list["own_pause"], true);

    // Disabling the extension releases its pause and auto-resumes the queue.
    release_extension_pause(&b, "community.queue");
    assert!(!b.downloads.lock().paused);

    // 5 more control calls succeed (total 6/min), 7th is rate-limited.
    for _ in 0..5 {
        let _ = rt
            .block_on(dispatch(
                b.clone(),
                ctx.clone(),
                "host.downloads.pause",
                json!({}),
            ))
            .unwrap();
    }
    let err = rt
        .block_on(dispatch(b.clone(), ctx, "host.downloads.pause", json!({})))
        .unwrap_err();
    assert!(err.to_string().contains("6/min"), "unexpected err: {err:#}");

    let mut q = b.downloads.lock();
    q.active.clear();
    q.running = None;
    q.paused = false;
    q.save();
}
