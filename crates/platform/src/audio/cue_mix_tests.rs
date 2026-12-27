use super::*;
use crate::audio::sfx::{ShuffleSfx, samples, wav};

/// `ms` of a constant stereo level.
fn tone(ms: usize, level: f32) -> Arc<[f32]> {
    vec![level; MIX_RATE as usize * ms / 1000 * MIX_CHANNELS].into()
}

/// Render `ms` and return the left channel.
fn render(mixer: &mut CueMixer, ms: usize, now: Instant) -> Vec<f32> {
    let mut out = vec![0.0; MIX_RATE as usize * ms / 1000 * MIX_CHANNELS];
    mixer.render(&mut out, now);
    out.as_chunks::<2>().0.iter().map(|[l, _]| *l).collect()
}

#[test]
fn a_new_cue_does_not_cut_the_one_still_sounding() {
    let t0 = Instant::now();
    let mut mixer = CueMixer::new(t0);
    mixer.apply(Command::Play(CueGroup::Shuffle, tone(20, 0.25)), t0);
    render(&mut mixer, 5, t0);
    mixer.apply(Command::Play(CueGroup::Navigation, tone(20, 0.5)), t0);
    let both = render(&mut mixer, 15, t0);
    assert!(both.iter().all(|s| (s - 0.75).abs() < 1e-6));
    let second_only = render(&mut mixer, 5, t0);
    assert!(second_only.iter().all(|s| (s - 0.5).abs() < 1e-6));
    assert!(render(&mut mixer, 5, t0).iter().all(|s| *s == 0.0));
}

#[test]
fn the_output_stays_open_between_cues_and_closes_when_unattended() {
    let t0 = Instant::now();
    let after = |ms| t0 + Duration::from_millis(ms);
    let mut mixer = CueMixer::new(t0);
    mixer.apply(Command::Play(CueGroup::Navigation, tone(5, 0.5)), t0);
    render(&mut mixer, 10, t0);
    assert!(!mixer.finished(after(30_000)), "asleep between two cues");
    mixer.apply(Command::Warm, after(50_000));
    assert!(!mixer.finished(after(100_000)), "activity keeps it open");
    assert!(mixer.finished(after(110_000)), "open for nobody");
}

#[test]
fn release_lets_the_last_cue_end_and_a_new_one_takes_it_back() {
    let t0 = Instant::now();
    let mut mixer = CueMixer::new(t0);
    mixer.apply(Command::Play(CueGroup::Navigation, tone(10, 0.5)), t0);
    mixer.apply(Command::Release, t0);
    assert!(!mixer.finished(t0 + LINGER), "still sounding");
    render(&mut mixer, 20, t0);
    assert!(!mixer.finished(t0), "the device still plays its buffer");
    assert!(mixer.finished(t0 + DRAIN));
    mixer.apply(Command::Warm, t0);
    assert!(!mixer.finished(t0 + DRAIN));
}

#[test]
fn stop_fades_only_its_own_group() {
    let t0 = Instant::now();
    let mut mixer = CueMixer::new(t0);
    mixer.apply(Command::Play(CueGroup::Intro, tone(100, 0.5)), t0);
    mixer.apply(Command::Play(CueGroup::Navigation, tone(100, 0.25)), t0);
    mixer.apply(Command::Stop(CueGroup::Intro), t0);
    let out = render(&mut mixer, 10, t0);
    assert!(out.windows(2).all(|w| matches!(w, [a, b] if b <= a)));
    assert!(out.first().is_some_and(|s| *s > 0.7), "no click");
    assert!(out.last().is_some_and(|s| (s - 0.25).abs() < 1e-6));
}

#[test]
fn voices_are_bounded_and_the_mix_never_clips_over() {
    let t0 = Instant::now();
    let mut mixer = CueMixer::new(t0);
    for _ in 0..MAX_VOICES * 2 {
        mixer.apply(Command::Play(CueGroup::Shuffle, tone(10, 0.4)), t0);
    }
    assert_eq!(mixer.voices.len(), MAX_VOICES);
    assert!(render(&mut mixer, 5, t0).iter().all(|s| *s == 1.0));
}

#[test]
fn decodes_the_generated_cues_at_the_right_length_and_level() {
    let source = samples(ShuffleSfx::Land);
    let decoded = decode_wav(&wav(&source)).unwrap();
    assert_eq!(decoded.len() / MIX_CHANNELS, 260 * 48, "260 ms at 48 kHz");
    let peak = |it: &mut dyn Iterator<Item = f32>| it.fold(0.0_f32, |m, s| m.max(s.abs()));
    let before = peak(&mut source.iter().map(|s| f32::from(*s) / 32_768.0));
    let after = peak(&mut decoded.iter().copied());
    assert!((before - after).abs() < 0.01, "{before} became {after}");
}

/// A WAV with a chunk to skip before `data`.
fn custom_wav(format: u16, channels: u16, bits: u16, data: &[u8]) -> Vec<u8> {
    let align = channels * bits / 8;
    let mut out = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0".to_vec();
    out.extend_from_slice(&format.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&MIX_RATE.to_le_bytes());
    out.extend_from_slice(&(MIX_RATE * u32::from(align)).to_le_bytes());
    out.extend_from_slice(&align.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"LIST\x03\0\0\0abc\0data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    out
}

#[test]
fn decodes_what_sound_packs_may_hold_and_refuses_the_rest() {
    let eight = decode_wav(&custom_wav(1, 1, 8, &[128, 192])).unwrap();
    assert_eq!(&eight[..], [0.0, 0.0, 0.5, 0.5]);
    let stereo24 = decode_wav(&custom_wav(1, 2, 24, &[0, 0, 0x40, 0, 0, 0xc0])).unwrap();
    assert_eq!(&stereo24[..], [0.5, -0.5]);
    assert!(decode_wav(&custom_wav(3, 1, 16, &[0, 0])).is_err());
    assert!(decode_wav(&custom_wav(1, 6, 16, &[0; 12])).is_err());
    assert!(decode_wav(&custom_wav(1, 1, 16, &[])).is_err());
    assert!(decode_wav(b"RIFF").is_err());
}

#[test]
fn cues_that_waited_for_the_device_do_not_burst() {
    let batch = vec![
        Command::Play(CueGroup::Shuffle, 1),
        Command::Warm,
        Command::Play(CueGroup::Navigation, 2),
        Command::Play(CueGroup::Shuffle, 3),
    ];
    let left: Vec<i32> = latest_per_group(batch)
        .into_iter()
        .filter_map(|c| match c {
            Command::Play(_, id) => Some(id),
            _ => None,
        })
        .collect();
    assert_eq!(left, [2, 3]);
}
