//! Standalone isolated QuickJS extension worker binary (`irori-ext-host`).
//!
//! Communicates exclusively over private `stdin`/`stdout` `Content-Length`
//! JSON-RPC 2.0 frames (`irori-helper-ipc`), enforces per-extension memory,
//! stack, and execution-deadline limits, and has zero GPUI dependencies.

#![forbid(unsafe_code)]

use std::fmt::{self, Write as _};
use std::io::Write as _;

use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::{Event, Id, Metadata, Subscriber, span};

#[cfg(test)]
mod launchfix_tests;
mod manifest;
mod pack_compile;
mod rpc;
mod sandbox;

struct StderrSubscriber {
    max_level: LevelFilter,
}

impl StderrSubscriber {
    fn from_env() -> Self {
        let max_level = std::env::var("RUST_LOG")
            .ok()
            .and_then(|v| parse_log_level(&v))
            .unwrap_or(LevelFilter::INFO);
        Self { max_level }
    }
}

fn parse_log_level(spec: &str) -> Option<LevelFilter> {
    // Support simple `RUST_LOG` level tokens (`debug`, `irori_ext_host=debug`).
    let token = spec
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .find_map(|part| match part.split_once('=') {
            Some((target, lvl)) if target.trim().eq_ignore_ascii_case("irori_ext_host") => {
                Some(lvl.trim())
            }
            Some(_) => None,
            None => Some(part),
        })?;
    match token.to_ascii_lowercase().as_str() {
        "off" => Some(LevelFilter::OFF),
        "error" => Some(LevelFilter::ERROR),
        "warn" => Some(LevelFilter::WARN),
        "info" => Some(LevelFilter::INFO),
        "debug" => Some(LevelFilter::DEBUG),
        "trace" => Some(LevelFilter::TRACE),
        _ => None,
    }
}

struct FieldFmt(String);

impl Visit for FieldFmt {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if !self.0.is_empty() {
            self.0.push(' ');
        }
        if field.name() == "message" {
            if write!(self.0, "{value:?}").is_err() {}
        } else if write!(self.0, "{}={value:?}", field.name()).is_err() {
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if !self.0.is_empty() {
            self.0.push(' ');
        }
        if field.name() == "message" {
            self.0.push_str(value);
        } else {
            self.0.push_str(field.name());
            self.0.push('=');
            self.0.push_str(value);
        }
    }
}

impl Subscriber for StderrSubscriber {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        *metadata.level() <= self.max_level
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        Some(self.max_level)
    }

    fn new_span(&self, _span: &span::Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &span::Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        if !self.enabled(event.metadata()) {
            return;
        }
        let mut fields = FieldFmt(String::new());
        event.record(&mut fields);
        let meta = event.metadata();
        let mut stderr = std::io::stderr().lock();
        drop(writeln!(
            stderr,
            "{} {}: {}",
            meta.level(),
            meta.target(),
            fields.0
        ));
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

fn main() {
    if tracing::subscriber::set_global_default(StderrSubscriber::from_env()).is_err() {
        // Already initialized.
    }

    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_time()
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

#[cfg(test)]
mod main_tests {
    use super::*;

    #[test]
    fn parse_log_level_handles_simple_and_targeted_specs() {
        assert_eq!(parse_log_level("debug"), Some(LevelFilter::DEBUG));
        assert_eq!(parse_log_level("WARN"), Some(LevelFilter::WARN));
        assert_eq!(parse_log_level("off"), Some(LevelFilter::OFF));
        assert_eq!(
            parse_log_level("other=trace,irori_ext_host=trace"),
            Some(LevelFilter::TRACE)
        );
        assert_eq!(parse_log_level("other=debug"), None);
        assert_eq!(parse_log_level("bogus"), None);
    }
}
