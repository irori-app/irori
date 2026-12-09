//! Process execution with line streaming, cancellation, and wall-clock timeouts.

use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context as _, Result};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

use super::{
    CommandSpec, ExecResult, RunOptions, Start, Stream, Tail, pump, spawn_command, terminate,
};

/// Run a command to completion, streaming lines and honouring cancellation.
pub async fn run(spec: &CommandSpec, opts: RunOptions) -> Result<ExecResult> {
    let (res, _) = run_inner(spec, opts, None).await?;
    Ok(res)
}

/// Run a command to completion with a wall-clock timeout. Returns the execution
/// result and whether the process was terminated because the timeout elapsed
/// (distinct from user cancellation via `opts.cancel`, which sets `aborted`).
pub async fn run_with_timeout(
    spec: &CommandSpec,
    opts: RunOptions,
    timeout: Duration,
) -> Result<(ExecResult, bool)> {
    run_inner(spec, opts, Some(timeout)).await
}

async fn run_inner(
    spec: &CommandSpec,
    mut opts: RunOptions,
    timeout: Option<Duration>,
) -> Result<(ExecResult, bool)> {
    tracing::debug!(command = %spec, "run");
    let mut cmd = spec.to_command(Start::Run)?;
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.stdin(if opts.stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let mut child = spawn_command(&mut cmd)
        .with_context(|| format!("failed to start {}", spec.program.display()))?;

    if let (Some(data), Some(mut stdin)) = (opts.stdin.take(), child.stdin.take()) {
        crate::task::spawn(async move {
            let _ = stdin.write_all(&data).await;
        });
    }

    let (tx, mut rx) = mpsc::channel::<(Stream, String)>(256);
    let out = child
        .stdout
        .take()
        .map(|s| pump(s, Stream::Stdout, tx.clone()));
    let err = child
        .stderr
        .take()
        .map(|s| pump(s, Stream::Stderr, tx.clone()));
    drop(tx);

    let mut log = match &opts.log_file {
        Some(path) => crate::log_cap::CappedLog::open(path, crate::log_cap::OPERATION_LOG_CAP)
            .await
            .ok(),
        None => None,
    };

    let limit = opts.capture_limit.unwrap_or(256 * 1024);
    let mut stdout = Tail::new(limit);
    let mut stderr = Tail::new(limit);
    let cancel = opts.cancel.clone().unwrap_or_default();
    let mut aborted = false;
    let mut timed_out = false;
    let has_timeout = timeout.is_some();
    let deadline = tokio::time::sleep(timeout.unwrap_or(Duration::ZERO));
    tokio::pin!(deadline);

    loop {
        tokio::select! {
            line = rx.recv() => match line {
                Some((stream, line)) => {
                    if let Some(f) = log.as_mut() {
                        let _ = f.write_line(&line).await;
                    }
                    if let Some(h) = opts.on_line.as_mut() {
                        h(stream, &line);
                    }
                    match stream {
                        Stream::Stdout => stdout.push(&line),
                        Stream::Stderr => stderr.push(&line),
                    }
                }
                None => break,
            },
            _ = cancel.cancelled(), if !aborted && !timed_out => {
                aborted = true;
                terminate(&mut child).await;
            }
            () = &mut deadline, if has_timeout && !aborted && !timed_out => {
                timed_out = true;
                terminate(&mut child).await;
            }
        }
    }
    for task in [out, err].into_iter().flatten() {
        let _ = task.await;
    }
    let status = child.wait().await?;
    if let Some(f) = log.as_mut() {
        let _ = f.flush().await;
    }
    Ok((
        ExecResult {
            code: if timed_out { None } else { status.code() },
            stdout: stdout.into_string(),
            stderr: stderr.into_string(),
            aborted: !timed_out && (aborted || cancel.is_cancelled()),
        },
        timed_out,
    ))
}

#[cfg(all(test, unix))]
mod tests {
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
        let (res, timed_out) =
            run_with_timeout(&fast, RunOptions::default(), Duration::from_secs(5))
                .await
                .unwrap();
        assert!(!timed_out);
        assert!(res.success());
        assert_eq!(res.stdout.trim(), "ok");
    }
}
