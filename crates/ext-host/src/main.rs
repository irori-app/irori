//! Standalone isolated QuickJS extension worker binary (`irori-ext-host`).
//!
//! Communicates exclusively over private `stdin`/`stdout` `Content-Length`
//! JSON-RPC 2.0 frames (`irori-helper-ipc`), enforces per-extension memory,
//! stack, and execution-deadline limits, and has zero GPUI dependencies.

#![forbid(unsafe_code)]

#[cfg(test)]
mod launchfix_tests;
mod manifest;
mod rpc;
mod sandbox;

fn main() {
    if tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .try_init()
        .is_err()
    {
        // Already initialized.
    }

    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            tracing::error!("irori-ext-host runtime failed: {e}");
            std::process::exit(1);
        }
    };

    let local = tokio::task::LocalSet::new();
    let code = match local.block_on(
        &rt,
        rpc::run_stdio_loop(tokio::io::stdin(), tokio::io::stdout()),
    ) {
        Ok(()) => 0,
        Err(e) => {
            tracing::error!("irori-ext-host exited with error: {e:#}");
            1
        }
    };
    rt.shutdown_background();
    std::process::exit(code);
}
