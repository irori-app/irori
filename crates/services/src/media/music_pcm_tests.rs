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
    assert!(steps.windows(2).all(|w| w[0] - w[1] <= 2));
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
