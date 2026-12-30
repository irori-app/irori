//! Safe re-exports of the Windows WASAPI PCM sink implemented in
//! `irori-platform`, keeping `irori-services` `#![forbid(unsafe_code)]`.

pub use irori_platform::audio::GainControl;
#[cfg(windows)]
pub use irori_platform::audio::{
    PCM_CHANNELS, PCM_RATE, PcmSink, PipeSink, drain_stdout_pcm, spawn_pipe_sink,
};
