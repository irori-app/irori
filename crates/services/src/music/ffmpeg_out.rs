//! The sound output on Linux and macOS: a second ffmpeg reading raw
//! samples on its stdin and playing them through the output trailers use
//! (PulseAudio, which PipeWire answers too, else ALSA; AudioToolbox on
//! macOS).

use std::ffi::OsString;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::process;
use tokio::io::AsyncWriteExt as _;
use tokio::process::{Child, ChildStdin};

use super::player::{CHANNELS, RATE, log_errors};
use crate::media::ffmpeg::Ffmpeg;

/// How long the output may take to play what it was given before it is
/// stopped.
const FINISH_TIMEOUT: Duration = Duration::from_secs(3);
/// How much sound PulseAudio holds ahead, in milliseconds. Its own default
/// is about two seconds, which would make every fade start that late.
const PULSE_BUFFER_MS: &str = "200";
/// Silence written after the music, so the output closing, which drops
/// what it still holds, drops silence and not the end of the fade out.
const SILENT_TAIL: Duration = Duration::from_millis(300);

pub(super) struct Output {
    child: Child,
    stdin: ChildStdin,
}

/// ffmpeg's arguments to play raw samples from its stdin on `device`.
pub(super) fn play_args(device: &str) -> Vec<OsString> {
    let rate = RATE.to_string();
    let channels = CHANNELS.to_string();
    // PulseAudio names the stream after the "file"; ALSA wants a device;
    // AudioToolbox wants `-`.
    let target = match device {
        "pulse" => "Irori",
        "alsa" => "default",
        _ => "-",
    };
    let mut args: Vec<OsString> = [
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "s16le",
        "-ar",
        &rate,
        "-ac",
        &channels,
        "-i",
        "pipe:0",
    ]
    .map(OsString::from)
    .to_vec();
    if device == "pulse" {
        args.extend(["-buffer_duration", PULSE_BUFFER_MS].map(OsString::from));
    }
    args.extend(["-f", device, target].map(OsString::from));
    args
}

impl Output {
    pub(super) async fn open(ffmpeg: &Ffmpeg) -> Result<Self> {
        let Some(device) = ffmpeg.audio_output.as_deref() else {
            bail!(
                "this ffmpeg can't play sound (it has no PulseAudio, ALSA or AudioToolbox output)"
            );
        };
        let mut child = process::spawn_fed(&ffmpeg.command(play_args(device)))?;
        let stdin = child.stdin.take().context("ffmpeg took no input")?;
        if let Some(stderr) = child.stderr.take() {
            irori_core::task::spawn(log_errors(stderr, "playing"));
        }
        Ok(Self { child, stdin })
    }

    /// Queue `samples`; waits while the output is full.
    pub(super) async fn write(&mut self, samples: Vec<i16>) -> Result<()> {
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        self.stdin
            .write_all(&bytes)
            .await
            .context("the sound output stopped")
    }

    /// Let what was queued play, then close the output.
    pub(super) async fn finish(mut self) {
        let silence =
            RATE as usize * usize::from(CHANNELS) * SILENT_TAIL.as_millis() as usize / 1000;
        if let Err(e) = self.write(vec![0; silence]).await {
            tracing::debug!("game music: {e:#}");
        }
        let Self { mut child, stdin } = self;
        drop(stdin);
        match tokio::time::timeout(FINISH_TIMEOUT, child.wait()).await {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => tracing::debug!("game music: waiting for ffmpeg: {e}"),
            Err(_) => {
                if let Err(e) = child.kill().await {
                    tracing::debug!("game music: stopping ffmpeg: {e}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_raw_stereo_from_stdin_on_each_output() {
        let args = |device| -> Vec<String> {
            play_args(device)
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        let pulse = args("pulse");
        assert_eq!(
            &pulse[3..11],
            ["-f", "s16le", "-ar", "48000", "-ac", "2", "-i", "pipe:0"]
        );
        assert_eq!(
            &pulse[11..],
            ["-buffer_duration", "200", "-f", "pulse", "Irori"]
        );
        assert_eq!(&args("alsa")[11..], ["-f", "alsa", "default"]);
        assert_eq!(&args("audiotoolbox")[11..], ["-f", "audiotoolbox", "-"]);
    }
}
