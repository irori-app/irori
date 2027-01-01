use super::*;

const LOUD: i16 = 10_000;

fn run_frames(envelope: &mut Envelope, count: usize) -> Vec<i16> {
    let mut out = vec![LOUD; count * usize::from(CHANNELS)];
    envelope.apply(&mut out);
    out
}

fn fade_in_frames() -> usize {
    frames(FADE_IN) as usize
}

#[test]
fn songs_fade_in_to_the_volume_chosen() {
    let mut envelope = Envelope::new(0.5);
    let start = run_frames(&mut envelope, 1);
    assert!(start[0] < 10, "starts near silence: {}", start[0]);
    let rest = run_frames(&mut envelope, fade_in_frames());
    assert_eq!(rest.last(), Some(&(LOUD / 2)));
    assert!(rest.iter().all(|s| *s <= LOUD / 2));
    assert!(rest.chunks(2).all(|f| f[0] == f[1]));
}

#[test]
fn a_pause_fades_to_silence_and_resuming_fades_back() {
    let mut envelope = Envelope::new(1.0);
    run_frames(&mut envelope, fade_in_frames() + 10);
    envelope.set_on(false);
    assert!(!envelope.silent());
    let out = run_frames(&mut envelope, frames(FADE_OUT) as usize + 1);
    assert_eq!(out.last(), Some(&0));
    assert!(envelope.silent());
    envelope.set_on(true);
    assert!(!envelope.silent());
    let back = run_frames(&mut envelope, fade_in_frames() + 1);
    assert!(back[0] < 10 && back.last() == Some(&LOUD));
}

#[test]
fn stopping_during_the_fade_in_goes_down_from_where_it_was() {
    let mut envelope = Envelope::new(1.0);
    let up = run_frames(&mut envelope, 100);
    envelope.set_on(false);
    let down = run_frames(&mut envelope, 1);
    assert!(down[0] <= up[up.len() - 1]);
}

#[test]
fn a_new_volume_glides_in_without_a_jump() {
    let mut envelope = Envelope::new(1.0);
    run_frames(&mut envelope, fade_in_frames() + 1);
    envelope.set_volume(0.2);
    let gliding = run_frames(&mut envelope, frames(VOLUME_GLIDE) as usize + 1);
    let steps: Vec<i16> = gliding.chunks(2).map(|f| f[0]).collect();
    let max_step = (f32::from(LOUD) / frames(VOLUME_GLIDE)).ceil() as i16;
    assert!(steps.windows(2).all(|w| w[0] - w[1] <= max_step));
    assert_eq!(steps.last(), Some(&(LOUD / 5)));
}

#[test]
fn samples_are_read_little_endian_whole_only() {
    assert_eq!(samples(&[0x34, 0x12, 0xff, 0xff, 0x01]), [0x1234, -1]);
}

#[test]
fn ffmpeg_reads_only_the_local_file_and_writes_raw_stereo() {
    let args: Vec<String> = decode_args(Path::new("/music/-a song.mp3"), Duration::ZERO, true)
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let input = args.iter().position(|a| a == "-i").unwrap();
    assert_eq!(args[input + 1], "file:/music/-a song.mp3");
    assert!(args.contains(&"-stream_loop".into()));
    let wl = args
        .iter()
        .position(|a| a == "-protocol_whitelist")
        .unwrap();
    assert_eq!(args[wl + 1], "file");
    assert_eq!(
        &args[args.len() - 7..],
        ["-ac", "2", "-ar", "48000", "-f", "s16le", "pipe:1"]
    );
}

#[test]
fn decode_args_uses_seek_and_omits_loop_when_resuming() {
    let args: Vec<String> = decode_args(
        Path::new("/music/theme.flac"),
        Duration::from_secs(12),
        true,
    )
    .iter()
    .map(|a| a.to_string_lossy().into_owned())
    .collect();
    assert!(!args.contains(&"-stream_loop".into()));
    assert!(args.contains(&"-ss".into()));
}

#[test]
fn plays_raw_stereo_from_stdin_on_each_output() {
    let args = |device| -> Vec<String> {
        output_play_args(device)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    };
    let pulse = args("pulse");
    assert_eq!(
        &pulse[3..19],
        [
            "-fflags",
            "nobuffer",
            "-flags",
            "low_delay",
            "-probesize",
            "32",
            "-analyzeduration",
            "0",
            "-f",
            "s16le",
            "-ar",
            "48000",
            "-ac",
            "2",
            "-i",
            "pipe:0",
        ]
    );
    assert_eq!(
        &pulse[19..],
        ["-buffer_duration", "60", "-f", "pulse", "Irori"]
    );
    assert_eq!(&args("alsa")[19..], ["-f", "alsa", "default"]);
    assert_eq!(&args("audiotoolbox")[19..], ["-f", "audiotoolbox", "-"]);
}

/// Infinite raw PCM reader that always returns `Poll::Ready` immediately,
/// simulating an unthrottled `ffmpeg` decoder keeping the OS pipe full.
struct AlwaysReadyPcm {
    sample: i16,
}

impl tokio::io::AsyncRead for AlwaysReadyPcm {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let bytes = self.sample.to_le_bytes();
        let cap = buf.remaining() - (buf.remaining() % 2);
        for _ in 0..(cap / 2) {
            buf.put_slice(&bytes);
        }
        std::task::Poll::Ready(Ok(()))
    }
}

type OnWrite = Box<dyn FnMut(usize, &[i16]) + Send>;

struct RecordingSink {
    chunks: Vec<Vec<i16>>,
    on_write: OnWrite,
}

impl PcmOutput for RecordingSink {
    async fn write_chunk(&mut self, samples: Vec<i16>) -> Result<()> {
        let idx = self.chunks.len();
        assert!(idx < 2_000, "RecordingSink exceeded bounded chunk cap");
        (self.on_write)(idx, &samples);
        self.chunks.push(samples);
        tokio::task::yield_now().await;
        Ok(())
    }
}

struct BlockingSink {
    started: Arc<tokio::sync::Notify>,
}

impl PcmOutput for BlockingSink {
    async fn write_chunk(&mut self, _samples: Vec<i16>) -> Result<()> {
        self.started.notify_one();
        std::future::pending::<Result<()>>().await
    }
}

#[test]
fn always_ready_decoder_never_starves_stop_cancellation() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let (_ctrl_tx, ctrl_rx) = watch::channel(AudioControl {
            volume: 1.0,
            paused: false,
        });
        let stop = CancellationToken::new();
        let stop_trigger = stop.clone();
        let immediate_stop = CancellationToken::new();
        let (ev_tx, _ev_rx) = mpsc::channel(4);
        let mut session = Session {
            envelope: Envelope::new(1.0),
            control: ctrl_rx,
            stop,
            immediate_stop,
            stopping: false,
        };
        session.apply_control();

        let trigger_at = (frames(FADE_IN) as usize / CHUNK_FRAMES) + 2;
        let mut reader = AlwaysReadyPcm { sample: LOUD };
        let mut sink = RecordingSink {
            chunks: Vec::new(),
            on_write: Box::new(move |idx, _| {
                if idx == trigger_at {
                    stop_trigger.cancel();
                }
            }),
        };

        let outcome = tokio::time::timeout(
            Duration::from_secs(2),
            pump_stream(&mut reader, &mut sink, &mut session, &ev_tx),
        )
        .await
        .expect("stop cancellation must not be starved by always-ready reader")
        .expect("pump_stream succeeds");
        assert_eq!(outcome, PumpOutcome::StoppedEarly);
        let fade_chunks = (frames(FADE_OUT) as usize).div_ceil(CHUNK_FRAMES);
        let after_stop = sink.chunks.len().saturating_sub(trigger_at + 1);
        assert!(
            after_stop <= fade_chunks + 1,
            "expected fade-out within <= {} chunks after stop, got {after_stop}",
            fade_chunks + 1
        );
        assert_eq!(sink.chunks.last().and_then(|c| c.last()), Some(&0));
    });
}

#[test]
fn always_ready_decoder_applies_volume_and_pause_without_starvation() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let (ctrl_tx, ctrl_rx) = watch::channel(AudioControl {
            volume: 1.0,
            paused: false,
        });
        let stop = CancellationToken::new();
        let immediate_stop = CancellationToken::new();
        let (ev_tx, _ev_rx) = mpsc::channel(4);
        let mut session = Session {
            envelope: Envelope::new(1.0),
            control: ctrl_rx,
            stop: stop.clone(),
            immediate_stop,
            stopping: false,
        };
        session.apply_control();

        let vol_at = (frames(FADE_IN) as usize / CHUNK_FRAMES) + 2;
        let pause_at = vol_at + (frames(VOLUME_GLIDE) as usize / CHUNK_FRAMES) + 3;
        let ctrl_for_sink = ctrl_tx.clone();
        let paused_notify = Arc::new(tokio::sync::Notify::new());
        let paused_signal = Arc::clone(&paused_notify);

        let mut reader = AlwaysReadyPcm { sample: LOUD };
        let mut sink = RecordingSink {
            chunks: Vec::new(),
            on_write: Box::new(move |idx, samples| {
                if idx == vol_at {
                    ctrl_for_sink.send_modify(|c| c.volume = 0.25);
                } else if idx == pause_at {
                    ctrl_for_sink.send_modify(|c| c.paused = true);
                } else if idx > pause_at && samples.last() == Some(&0) {
                    paused_signal.notify_one();
                }
            }),
        };

        let pump = tokio::spawn(async move {
            let outcome = pump_stream(&mut reader, &mut sink, &mut session, &ev_tx).await?;
            Ok::<_, anyhow::Error>((outcome, sink.chunks))
        });

        tokio::time::timeout(Duration::from_secs(2), paused_notify.notified())
            .await
            .expect("pause must reach silence without starvation");

        // Resume briefly, then stop cleanly.
        ctrl_tx.send_modify(|c| c.paused = false);
        tokio::task::yield_now().await;
        stop.cancel();

        let (outcome, chunks) = tokio::time::timeout(Duration::from_secs(2), pump)
            .await
            .expect("resumed stream stops cleanly")
            .unwrap()
            .unwrap();
        assert_eq!(outcome, PumpOutcome::StoppedEarly);

        let before_vol = chunks[vol_at].last().copied().unwrap_or_default();
        let settled_vol = chunks[pause_at - 1].last().copied().unwrap_or_default();
        assert_eq!(before_vol, LOUD);
        assert_eq!(settled_vol, LOUD / 4);
    });
}

#[test]
fn dropping_control_sender_triggers_stop_even_with_full_pipe() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let (ctrl_tx, ctrl_rx) = watch::channel(AudioControl {
            volume: 1.0,
            paused: false,
        });
        let stop = CancellationToken::new();
        let immediate_stop = CancellationToken::new();
        let (ev_tx, _ev_rx) = mpsc::channel(4);
        let mut session = Session {
            envelope: Envelope::new(1.0),
            control: ctrl_rx,
            stop,
            immediate_stop,
            stopping: false,
        };
        session.apply_control();

        let mut tx_slot = Some(ctrl_tx);
        let mut reader = AlwaysReadyPcm { sample: LOUD };
        let mut sink = RecordingSink {
            chunks: Vec::new(),
            on_write: Box::new(move |idx, _| {
                if idx == 5 {
                    tx_slot.take();
                }
            }),
        };

        let outcome = tokio::time::timeout(
            Duration::from_secs(2),
            pump_stream(&mut reader, &mut sink, &mut session, &ev_tx),
        )
        .await
        .expect("dropping control sender must stop pump_stream")
        .expect("pump_stream succeeds");
        assert_eq!(outcome, PumpOutcome::StoppedEarly);
    });
}

#[test]
fn immediate_stop_cancels_blocked_sink_write() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let (_ctrl_tx, ctrl_rx) = watch::channel(AudioControl {
            volume: 1.0,
            paused: false,
        });
        let stop = CancellationToken::new();
        let immediate_stop = CancellationToken::new();
        let immediate_trigger = immediate_stop.clone();
        let (ev_tx, _ev_rx) = mpsc::channel(4);
        let mut session = Session {
            envelope: Envelope::new(1.0),
            control: ctrl_rx,
            stop,
            immediate_stop,
            stopping: false,
        };
        session.apply_control();

        let started = Arc::new(tokio::sync::Notify::new());
        let mut reader = AlwaysReadyPcm { sample: LOUD };
        let mut sink = BlockingSink {
            started: Arc::clone(&started),
        };

        let pump =
            tokio::spawn(
                async move { pump_stream(&mut reader, &mut sink, &mut session, &ev_tx).await },
            );

        started.notified().await;
        immediate_trigger.cancel();

        let outcome = tokio::time::timeout(Duration::from_secs(2), pump)
            .await
            .expect("immediate_stop must interrupt blocked write")
            .unwrap()
            .unwrap();
        assert_eq!(outcome, PumpOutcome::Aborted);
    });
}

#[test]
fn play_on_works_from_non_tokio_ui_thread() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    // Calling `play_on` outside `rt.enter()` must not panic with "no reactor running".
    let mut stream = play_on(
        rt.handle(),
        PathBuf::from("/nonexistent/song.mp3"),
        Duration::ZERO,
        false,
        0.5,
        false,
    );
    let ev = rt.block_on(stream.events.recv());
    assert!(matches!(ev, Some(MusicEvent::Failed(_))));
}
