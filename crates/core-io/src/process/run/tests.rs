use super::*;

#[tokio::test]
async fn run_with_timeout_kills_stalled_process_without_marking_aborted() {
    let slow = CommandSpec::new("sh").args(["-c", "sleep 30"]);
    let (res, timed_out) =
        run_with_timeout(&slow, RunOptions::default(), Duration::from_millis(120))
            .await
            .unwrap();
    assert!(timed_out);
    assert!(!res.aborted);
    assert!(!res.success());

    let fast = CommandSpec::new("sh").args(["-c", "echo ok"]);
    let (res, timed_out) = run_with_timeout(&fast, RunOptions::default(), Duration::from_secs(5))
        .await
        .unwrap();
    assert!(!timed_out);
    assert!(res.success());
    assert_eq!(res.stdout.trim(), "ok");
}

#[tokio::test]
async fn keep_stdin_open_delivers_cancel_line_before_termination() {
    let cancel = crate::process::CancellationToken::new();
    let trigger = cancel.clone();
    let spec = CommandSpec::new("sh").args([
        "-c",
        "echo ready; if IFS= read -r line; then echo \"got:$line\"; else echo eof; fi",
    ]);
    let res = run(
        &spec,
        RunOptions::default()
            .cancel(cancel)
            .cancel_stdin_line(b"cancel\n")
            .on_line(move |stream, line| {
                if stream == Stream::Stdout && line == "ready" {
                    trigger.cancel();
                }
            }),
    )
    .await
    .unwrap();
    assert!(res.aborted);
    assert!(
        res.stdout.contains("got:cancel"),
        "expected cooperative cancel line on stdin, got stdout: {:?}",
        res.stdout
    );
}
