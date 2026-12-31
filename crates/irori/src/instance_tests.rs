use super::*;

fn receive(stream: TcpStream, token: &str) -> Option<Received> {
    stream.set_nonblocking(true).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let stream = tokio::net::TcpStream::from_std(stream).unwrap();
        receive_async(stream, token).await
    })
}

#[test]
fn forwards_arguments_without_losing_spaces_or_empty_values() {
    let dir = tempfile::tempdir().unwrap();
    let primary = primary(dir.path());
    let worker = std::thread::spawn(move || {
        let _lock = primary._lock;
        let (stream, _) = primary.listener.accept().unwrap();
        receive(stream, &primary.token).unwrap()
    });
    let args = vec!["--launch".into(), "gog/game with spaces".into(), "".into()];
    assert!(matches!(
        acquire_in(dir.path(), &args, None).unwrap(),
        Acquired::Forwarded(Forwarded::Sent)
    ));
    let received = worker.join().unwrap();
    assert_eq!(received.args, args);
    assert!(received.waiter.is_none());
    assert!(matches!(
        acquire_in(dir.path(), &[], None).unwrap(),
        Acquired::Primary(_)
    ));
}

fn deck() -> StreamClient {
    StreamClient {
        width: 1280,
        height: 800,
        fps: "60".into(),
        hdr: false,
    }
}

fn overlay() -> SteamLaunch {
    SteamLaunch {
        preload: vec!["/home/me/.steam/root/ubuntu12_64/gameoverlayrenderer.so".into()],
        overlay_game_id: Some("13853614418917539840".into()),
    }
}

fn primary(dir: &Path) -> Instance {
    match acquire_in(dir, &[], None).unwrap() {
        Acquired::Primary(instance) => instance,
        Acquired::Forwarded(_) => panic!("no instance should be running"),
    }
}

#[test]
fn a_waiting_instance_hears_how_the_session_ended() {
    let dir = tempfile::tempdir().unwrap();
    let primary = primary(dir.path());
    let worker = std::thread::spawn(move || {
        let _lock = primary._lock;
        let (stream, _) = primary.listener.accept().unwrap();
        let received = receive(stream, &primary.token).unwrap();
        let waiter = received.waiter.unwrap();
        assert_eq!(waiter.client(), Some(&deck()));
        assert_eq!(waiter.steam(), Some(&overlay()));
        waiter.finish(Some("Hades isn't installed"));
        received.args
    });
    let args = vec!["--launch".into(), "gog/1".into(), "--wait".into()];
    let Acquired::Forwarded(Forwarded::Waiting(stream)) = acquire_in(
        dir.path(),
        &args,
        Some(Caller {
            stream: Some(deck()),
            steam: Some(overlay()),
        }),
    )
    .unwrap() else {
        panic!("the waiting instance should stay connected");
    };
    assert_eq!(read_outcome(stream), Err("Hades isn't installed".into()));
    assert_eq!(worker.join().unwrap(), args);
}

#[test]
fn the_running_instance_hears_a_waiter_hang_up() {
    let dir = tempfile::tempdir().unwrap();
    let primary = primary(dir.path());
    let worker = std::thread::spawn(move || {
        let _lock = primary._lock;
        let (stream, _) = primary.listener.accept().unwrap();
        let received = receive(stream, &primary.token).unwrap();
        received.waiter.unwrap().wait_for_hangup();
    });
    let Acquired::Forwarded(Forwarded::Waiting(stream)) = acquire_in(
        dir.path(),
        &["--big-picture".into()],
        Some(Caller::default()),
    )
    .unwrap() else {
        panic!("the waiting instance should stay connected");
    };
    drop(stream);
    worker.join().unwrap();
}

#[test]
fn forwarding_never_starts_an_instance() {
    let dir = tempfile::tempdir().unwrap();
    let args = vec!["--save-clip".to_string()];
    assert!(!forward_in(dir.path(), &args).unwrap());
    drop(primary(dir.path()));
    assert!(!forward_in(dir.path(), &args).unwrap());
    let primary = primary(dir.path());
    let worker = std::thread::spawn(move || {
        let _lock = primary._lock;
        let (stream, _) = primary.listener.accept().unwrap();
        receive(stream, &primary.token).unwrap().args
    });
    assert!(forward_in(dir.path(), &args).unwrap());
    assert_eq!(worker.join().unwrap(), args);
}

#[test]
fn rejects_unauthenticated_invocations() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    client
        .write_all(br#"{"token":"wrong","args":["--launch","gog/1"]}"#)
        .unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();
    assert!(receive(listener.accept().unwrap().0, "secret").is_none());
}

#[test]
fn async_serve_forwards_args_waiters_and_rejects_bad_tokens() {
    let dir = tempfile::tempdir().unwrap();
    let primary = primary(dir.path());
    let port = primary.listener.local_addr().unwrap().port();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    serve(primary, rt.handle(), move |received| {
        let _ = tx.send(received);
    })
    .unwrap();

    let mut bad = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    bad.write_all(br#"{"token":"wrong","args":["irori://bad"]}"#)
        .unwrap();
    bad.shutdown(std::net::Shutdown::Write).unwrap();
    let mut ack = [0u8; 1];
    assert!(bad.read_exact(&mut ack).is_err());

    let deep_link = vec!["irori://launch/gog/42".to_string()];
    assert!(matches!(
        acquire_in_with_token(
            dir.path(),
            &deep_link,
            None,
            Some("wayland-token-123".to_string())
        )
        .unwrap(),
        Acquired::Forwarded(Forwarded::Sent)
    ));
    let received = rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(received.args, deep_link);
    assert!(received.waiter.is_none());
    assert_eq!(
        received.activation_token.as_deref(),
        Some("wayland-token-123")
    );

    let wait_args = vec!["--launch".to_string(), "gog/42".to_string()];
    let Acquired::Forwarded(Forwarded::Waiting(stream)) = acquire_in(
        dir.path(),
        &wait_args,
        Some(Caller {
            stream: Some(deck()),
            steam: None,
        }),
    )
    .unwrap() else {
        panic!("expected waiting stream");
    };
    let received = rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(received.args, wait_args);
    let waiter = received.waiter.unwrap();
    assert_eq!(waiter.client(), Some(&deck()));
    waiter.finish(None);
    assert_eq!(read_outcome(stream), Ok(()));
}

#[test]
fn invocation_json_keeps_backwards_compatibility_without_activation_token() {
    let legacy: Invocation =
        serde_json::from_str(r#"{"token":"abc","args":["--quick-launch"]}"#).unwrap();
    assert_eq!(legacy.token, "abc");
    assert_eq!(legacy.args, vec!["--quick-launch"]);
    assert!(legacy.activation_token.is_none());

    let with_token: Invocation = serde_json::from_str(
        r#"{"token":"abc","args":["--quick-launch"],"activation_token":"tok-9"}"#,
    )
    .unwrap();
    assert_eq!(with_token.activation_token.as_deref(), Some("tok-9"));
}

#[test]
fn forwards_silent_shortcut_launch_and_parses_without_window() {
    let dir = tempfile::tempdir().unwrap();
    let primary = primary(dir.path());
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    serve(primary, rt.handle(), move |received| {
        let _ = tx.send(received);
    })
    .unwrap();

    let shortcut_args = vec![
        "--launch".to_string(),
        "gog/42".to_string(),
        "--minimized".to_string(),
    ];
    assert!(matches!(
        acquire_in(dir.path(), &shortcut_args, None).unwrap(),
        Acquired::Forwarded(Forwarded::Sent)
    ));
    let received = rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(received.args, shortcut_args);
    let cli = crate::cli::Cli::parse(received.args);
    assert!(cli.has_request());
    assert!(cli.launch_without_window());
    assert!(cli.launches_silently(false));
    assert!(crate::cli::validate_forwarded_instance(&cli).is_ok());

    // Re-invoking Irori without arguments asks the primary to show its window.
    assert!(matches!(
        acquire_in(dir.path(), &[], None).unwrap(),
        Acquired::Forwarded(Forwarded::Sent)
    ));
    let show = rx.recv_timeout(Duration::from_secs(3)).unwrap();
    let show_cli = crate::cli::Cli::parse(show.args);
    assert!(!show_cli.has_request());
}
