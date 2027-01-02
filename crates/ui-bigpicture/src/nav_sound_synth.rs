//! Procedural tactile console sound synthesizer for Big Picture (`Soft` and
//! `Classic` palettes). Every cue stays under 200 ms with smooth attack/release
//! envelopes so fast controller navigation never clicks or fatigues the ears.

use irori_settings_schema::big_picture_prefs::NavSounds;

use crate::nav_sound::{Cue, RATE};

/// Synthesize `cue` in `style` at `gain` (`0.0..=1.0`) as 16-bit mono PCM at [`RATE`].
pub(crate) fn synth_samples(style: NavSounds, cue: Cue, gain: f32) -> Vec<i16> {
    if style == NavSounds::Off {
        return Vec::new();
    }
    // Keep Bump extra gentle so edge collisions feel subtle and cozy.
    let cue_trim = match cue {
        Cue::Bump => 0.52,
        Cue::KeyboardKey => 0.78,
        Cue::KeyboardBackspace => 0.74,
        Cue::Launch => 1.03,
        Cue::Achievement => 1.0,
        Cue::AchievementRare => 1.0,
        _ => 1.0,
    };
    let peak_cap = if matches!(cue, Cue::Achievement | Cue::AchievementRare) {
        0.55 * f32::from(i16::MAX)
    } else {
        0.45 * f32::from(i16::MAX)
    };
    let peak = (0.34 * cue_trim * gain.clamp(0.0, 1.0) * f32::from(i16::MAX)).min(peak_cap);

    let (soft_ms, classic_ms): (usize, usize) = match cue {
        Cue::Move => (38, 30),
        Cue::Bump => (46, 42),
        Cue::Confirm => (145, 125),
        Cue::Back => (115, 105),
        Cue::Tab => (95, 85),
        Cue::MenuOpen => (135, 125),
        Cue::MenuClose => (100, 95),
        Cue::KeyboardOpen => (112, 105),
        Cue::KeyboardKey => (26, 22),
        Cue::KeyboardBackspace => (36, 32),
        Cue::Toggle => (52, 48),
        Cue::Launch => (390, 390),
        Cue::Achievement => (1750, 1750),
        Cue::AchievementRare => (1750, 1750),
    };
    let total_ms = match style {
        NavSounds::Soft => soft_ms,
        NavSounds::Classic => classic_ms,
        NavSounds::Off => 0,
    };
    let len = (RATE as usize * total_ms) / 1000;
    let mut buf = vec![0.0_f32; len];

    match style {
        NavSounds::Soft => synth_soft(&mut buf, cue),
        NavSounds::Classic => synth_classic(&mut buf, cue),
        NavSounds::Off => {}
    }

    // Softly taper the final 4 ms so no cue ever ends with a pop.
    let fade_out = ((RATE as usize) * 4 / 1000).min(len);
    for i in 0..fade_out {
        let k = (fade_out - 1 - i) as f32 / fade_out as f32;
        buf[len - fade_out + i] *= k;
    }

    let max_abs = buf.iter().fold(0.0_f32, |m, v| m.max(v.abs())).max(1.0);
    buf.into_iter()
        .map(|v| {
            ((v / max_abs) * peak)
                .round()
                .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
        })
        .collect()
}

struct Env {
    start_ms: usize,
    len_ms: usize,
    decay_s: f32,
    attack_s: f32,
    amp: f32,
}

fn add_env(buf: &mut [f32], e: Env, mut wave: impl FnMut(f32) -> f32) {
    let start = (RATE as usize * e.start_ms) / 1000;
    let count = ((RATE as usize * e.len_ms) / 1000).min(buf.len().saturating_sub(start));
    for i in 0..count {
        let t = i as f32 / RATE as f32;
        let env = (1.0 - (-t / e.attack_s).exp()) * (-t / e.decay_s).exp();
        buf[start + i] += wave(t) * env * e.amp;
    }
}

fn add_chirp(buf: &mut [f32], e: Env, f_start: f32, f_end: f32, h2: f32) {
    let mut phase = 0.0_f32;
    let decay_h2 = e.decay_s * 0.55;
    add_env(buf, e, move |t| {
        let freq = f_end + (f_start - f_end) * (-t / 0.0045).exp();
        phase += std::f32::consts::TAU * freq / RATE as f32;
        phase.sin() + h2 * (2.0 * phase).sin() * (-t / decay_h2).exp()
    });
}

fn add_bell(buf: &mut [f32], e: Env, freq: f32, h2: f32) {
    let (d2, d3) = (e.decay_s * 0.5, e.decay_s * 0.28);
    add_env(buf, e, move |t| {
        let p = std::f32::consts::TAU * freq * t;
        p.sin()
            + h2 * (2.0 * p).sin() * (-t / d2).exp()
            + (h2 * 0.35) * (3.0 * p).sin() * (-t / d3).exp()
    });
}

fn env(start_ms: usize, len_ms: usize, decay_s: f32, attack_s: f32, amp: f32) -> Env {
    Env {
        start_ms,
        len_ms,
        decay_s,
        attack_s,
        amp,
    }
}

fn synth_soft(buf: &mut [f32], cue: Cue) {
    match cue {
        Cue::Move => add_chirp(buf, env(0, 36, 0.009, 0.0018, 0.82), 940.0, 520.0, 0.22),
        Cue::Bump => add_chirp(buf, env(0, 44, 0.013, 0.0025, 0.85), 240.0, 138.0, 0.14),
        Cue::Confirm => {
            add_chirp(buf, env(0, 55, 0.015, 0.002, 0.45), 860.0, 523.25, 0.15);
            add_bell(buf, env(22, 120, 0.036, 0.003, 0.62), 1046.5, 0.26);
            add_bell(buf, env(46, 98, 0.034, 0.003, 0.44), 1568.0, 0.18);
        }
        Cue::Back => {
            add_bell(buf, env(0, 62, 0.020, 0.0025, 0.56), 783.99, 0.16);
            add_bell(buf, env(34, 80, 0.026, 0.003, 0.50), 587.33, 0.12);
        }
        Cue::Tab => {
            add_chirp(buf, env(0, 40, 0.012, 0.0018, 0.52), 740.0, 659.25, 0.18);
            add_bell(buf, env(26, 68, 0.022, 0.0025, 0.54), 987.77, 0.24);
        }
        Cue::MenuOpen => {
            add_bell(buf, env(0, 75, 0.024, 0.003, 0.48), 587.33, 0.18);
            add_bell(buf, env(22, 90, 0.030, 0.003, 0.54), 880.00, 0.22);
            add_bell(buf, env(46, 88, 0.034, 0.003, 0.46), 1174.66, 0.26);
        }
        Cue::MenuClose => {
            add_bell(buf, env(0, 52, 0.018, 0.0025, 0.48), 880.00, 0.16);
            add_bell(buf, env(26, 72, 0.024, 0.003, 0.56), 587.33, 0.14);
        }
        Cue::KeyboardOpen => {
            add_chirp(buf, env(0, 36, 0.012, 0.0018, 0.46), 620.0, 783.99, 0.20);
            add_bell(buf, env(24, 65, 0.022, 0.002, 0.52), 1046.50, 0.24);
            add_bell(buf, env(48, 62, 0.024, 0.0025, 0.48), 1318.51, 0.24);
        }
        Cue::KeyboardKey => add_chirp(buf, env(0, 24, 0.0065, 0.0012, 0.85), 1280.0, 690.0, 0.28),
        Cue::KeyboardBackspace => {
            add_chirp(buf, env(0, 34, 0.010, 0.0018, 0.82), 510.0, 290.0, 0.16);
        }
        Cue::Toggle => {
            add_chirp(buf, env(0, 20, 0.0055, 0.001, 0.52), 820.0, 580.0, 0.20);
            add_bell(buf, env(16, 36, 0.012, 0.0014, 0.68), 1318.51, 0.26);
        }
        Cue::Launch => synth_sword_draw(buf),
        Cue::Achievement => synth_v2_achievement(buf, false),
        Cue::AchievementRare => synth_v2_achievement(buf, true),
    }
}

type ClassicNote = (usize, usize, f32, f32, f32, f32, f32, f32);

fn synth_classic(buf: &mut [f32], cue: Cue) {
    if cue == Cue::Launch {
        synth_sword_draw(buf);
        return;
    }
    if matches!(cue, Cue::Achievement | Cue::AchievementRare) {
        synth_v2_achievement(buf, cue == Cue::AchievementRare);
        return;
    }
    // (start_ms, len_ms, freq, ratio, index, decay_s, attack_s, amp)
    let notes: &[ClassicNote] = match cue {
        Cue::Move => &[(0, 28, 1174.66, 2.0, 0.65, 0.008, 0.0015, 0.78)],
        Cue::Bump => &[(0, 40, 196.00, 1.5, 0.45, 0.012, 0.002, 0.82)],
        Cue::Confirm => &[
            (0, 60, 1046.50, 2.0, 0.75, 0.022, 0.002, 0.62),
            (36, 88, 1568.00, 2.0, 0.60, 0.032, 0.002, 0.66),
        ],
        Cue::Back => &[
            (0, 54, 783.99, 2.0, 0.55, 0.018, 0.002, 0.58),
            (32, 72, 523.25, 2.0, 0.45, 0.025, 0.002, 0.54),
        ],
        Cue::Tab => &[
            (0, 42, 880.00, 2.0, 0.60, 0.014, 0.0018, 0.55),
            (24, 60, 1318.51, 2.0, 0.55, 0.020, 0.002, 0.58),
        ],
        Cue::MenuOpen => &[
            (0, 55, 587.33, 2.0, 0.65, 0.020, 0.002, 0.52),
            (24, 65, 880.00, 2.0, 0.60, 0.024, 0.002, 0.56),
            (48, 76, 1174.66, 2.0, 0.55, 0.028, 0.002, 0.58),
        ],
        Cue::MenuClose => &[
            (0, 46, 880.00, 2.0, 0.50, 0.016, 0.002, 0.52),
            (24, 68, 587.33, 2.0, 0.45, 0.022, 0.002, 0.56),
        ],
        Cue::KeyboardOpen => &[
            (0, 40, 783.99, 2.0, 0.65, 0.014, 0.0015, 0.54),
            (24, 48, 1046.50, 2.0, 0.60, 0.018, 0.0015, 0.56),
            (48, 56, 1318.51, 2.0, 0.55, 0.022, 0.0018, 0.58),
        ],
        Cue::KeyboardKey => &[(0, 20, 1479.98, 2.0, 0.70, 0.006, 0.001, 0.80)],
        Cue::KeyboardBackspace => &[(0, 30, 440.00, 1.5, 0.55, 0.009, 0.0015, 0.76)],
        Cue::Toggle => &[
            (0, 20, 987.77, 2.0, 0.65, 0.006, 0.001, 0.54),
            (14, 32, 1318.51, 2.0, 0.60, 0.010, 0.0012, 0.68),
        ],
        Cue::Launch | Cue::Achievement | Cue::AchievementRare => &[],
    };
    for &(start_ms, len_ms, freq, ratio, index, decay_s, attack_s, amp) in notes {
        let mod_decay = decay_s * 0.45;
        add_env(
            buf,
            env(start_ms, len_ms, decay_s, attack_s, amp),
            move |t| {
                let p = std::f32::consts::TAU * freq * t;
                (p + index * (-t / mod_decay).exp() * (p * ratio).sin()).sin()
            },
        );
    }
}

/// Physically-modeled sword unsheathe (`Cue::Launch`, 390 ms):
/// crisp 0 ms tsuba/habaki unlock click, subtle wooden scabbard mid-body,
/// upward-sweeping high-Q metallic blade resonators, smooth tip shimmer,
/// double 6.4 kHz low-pass roll-off, and light Schroeder room air.
fn synth_sword_draw(buf: &mut [f32]) {
    let n = buf.len();
    if n == 0 {
        return;
    }
    let sr = RATE as f32;
    let tau = std::f32::consts::TAU;
    let mut rng = 2026_u32;

    // 1) Crisp 0 ms guard-unlock click for immediate tactile Play response.
    let c_len = ((RATE as usize * 55) / 1000).min(n);
    let mut c_exc = Vec::with_capacity(c_len);
    for i in 0..c_len {
        let t = i as f32 / sr;
        c_exc.push(next_gauss(&mut rng) * (-t / 0.0011).exp());
    }
    for (f_hz, gain, q) in [
        (1850.0_f32, 0.36_f32, 12.0_f32),
        (2420.0, 0.54, 15.0),
        (3780.0, 0.38, 18.0),
        (5200.0, 0.14, 16.0),
    ] {
        let mut lp = 0.0_f32;
        let mut bp = 0.0_f32;
        let damp = 1.0 / q;
        let f_c = (2.0 * (std::f32::consts::PI * f_hz / sr).sin()).min(0.95);
        for (i, &x) in c_exc.iter().enumerate() {
            let t = i as f32 / sr;
            let hp = x - lp - damp * bp;
            bp += f_c * hp;
            lp += f_c * bp;
            let att = 1.0 - (-t / 0.0002).exp();
            buf[i] += bp * gain * att * 0.44;
        }
    }

    // Solid wooden scabbard anchor thump at t = 0.
    let t_len = ((RATE as usize * 60) / 1000).min(n);
    let mut tph = 0.0_f32;
    for (i, slot) in buf.iter_mut().take(t_len).enumerate() {
        let t = i as f32 / sr;
        tph += tau * (118.0 + 82.0 * (-t / 0.0085).exp()) / sr;
        *slot += tph.sin() * (-t / 0.022).exp() * (1.0 - (-t / 0.0010).exp()) * 0.19;
    }

    // 2) Sweeping high-Q steel blade draw + subtle hollow scabbard mid-body.
    let d_start = (RATE as usize * 11) / 1000;
    let d_len = ((RATE as usize * 175) / 1000).min(n.saturating_sub(d_start));
    if d_len == 0 {
        return;
    }
    let ring_n = (d_len + (RATE as usize * 240) / 1000).min(n.saturating_sub(d_start));
    let mut exc = vec![0.0_f32; ring_n];
    let mut prev_r = 0.0_f32;
    let denom = (d_len - 1).max(1) as f32;
    for (i, slot) in exc.iter_mut().take(d_len).enumerate() {
        let u = i as f32 / denom;
        let r = next_gauss(&mut rng);
        let hp = r - 0.78 * prev_r;
        prev_r = r;
        let accent = 0.88 + 0.24 * (-((u - 0.80) / 0.14).powi(2)).exp();
        let vel = u.powf(0.50) * (1.0 - u.powf(5.0)) * (1.0 - (-u / 0.05).exp()) * accent;
        *slot = hp * vel;
    }

    let top_trim = 0.44_f32;
    let bands: [(f32, f32, f32, f32); 6] = [
        (980.0, 1480.0, 0.20, 11.0),
        (1650.0, 2680.0, 0.34, 22.0),
        (2320.0, 3780.0, 0.40, 26.0),
        (3180.0, 5080.0, 0.35, 28.0),
        (4220.0, 6550.0, 0.26 * top_trim, 26.0),
        (5400.0, 8100.0, 0.15 * top_trim, 22.0),
    ];
    for (idx, (f0, f1, gain, q)) in bands.into_iter().enumerate() {
        let mut lp = 0.0_f32;
        let mut bp = 0.0_f32;
        let damp_draw = 1.0 / q;
        let damp_ring = if idx == 0 {
            1.0 / (q * 0.7)
        } else {
            1.0 / (q * 1.95)
        };
        for (i, &x) in exc.iter().enumerate() {
            let (fc, damp) = if i < d_len {
                let u = i as f32 / denom;
                (f0 + (f1 - f0) * u.powf(1.35), damp_draw)
            } else {
                (f1, damp_ring)
            };
            let f_c = (2.0 * (std::f32::consts::PI * fc.min(sr * 0.43) / sr).sin()).min(0.95);
            let hp = x - lp - damp * bp;
            bp += f_c * hp;
            lp += f_c * bp;
            buf[d_start + i] += bp * gain * 0.54;
        }
    }

    // 3) Seamless blade-tip shimmer peaking smoothly at exit, then decaying silkily.
    let tip_i = d_start + ((d_len as f32) * 0.76) as usize;
    let tip_len = ((RATE as usize * 230) / 1000).min(n.saturating_sub(tip_i));
    let dec = 0.098_f32;
    let tip_modes: [(f32, f32, f32); 3] = [
        (bands[1].1, 0.16, 1.00),
        (bands[2].1, 0.17, 0.84),
        (bands[3].1, 0.10 * top_trim, 0.62),
    ];
    for i in 0..tip_len {
        let t = i as f32 / sr;
        let env = 1.0 - (-t / 0.024).exp();
        let mut sh = 0.0_f32;
        for (f, a, dm) in tip_modes {
            let pair = 0.55 * (tau * f * t).sin() + 0.45 * (tau * f * 1.0032 * t).sin();
            sh += a * pair * (-t / (dec * dm)).exp();
        }
        buf[tip_i + i] += sh * env * 0.21;
    }

    // Double smooth Butterworth low-pass (6.4 kHz + 7.55 kHz) + light Schroeder room air.
    apply_biquad_lowpass(buf, 6400.0);
    apply_biquad_lowpass(buf, 6400.0 * 1.18);
    apply_schroeder_reverb(buf, 0.14, 0.38, 5400.0);

    // Gentle 2 ms fade-in and 52 ms curved fade-out.
    let fade_in = ((RATE as usize * 2) / 1000).min(n);
    for (i, s) in buf.iter_mut().take(fade_in).enumerate() {
        *s *= i as f32 / fade_in.max(1) as f32;
    }
    let fade_out = ((RATE as usize * 52) / 1000).min(n);
    for i in 0..fade_out {
        let k = (fade_out - 1 - i) as f32 / fade_out.max(1) as f32;
        buf[n - fade_out + i] *= k.powf(1.6);
    }
}

/// V2 harmonic achievement unlock chime (`1750 ms` at 48 kHz, matching
/// `fonte/v2.js` and `assets/{comum,rara}.wav`):
/// - Common: sine partials `[640, 1290, 2015]` Hz, 0.8 s exponential decay
/// - Rare: sine partials `[510, 1023, 1586, 2525, 3227]` Hz, 1.6 s exponential decay
/// - Per-partial stagger `14 ms`, `9 ms` linear attack from `1e-4` to `0.058 / (i + 1)`,
///   exponential ramp to `1e-5`, stopping at `start + 1.7 s`.
fn synth_v2_achievement(buf: &mut [f32], rare: bool) {
    let n = buf.len();
    if n == 0 {
        return;
    }
    let notes: &[f32] = if rare {
        &[510.0, 1023.0, 1586.0, 2525.0, 3227.0]
    } else {
        &[640.0, 1290.0, 2015.0]
    };
    let decay_s = if rare { 1.6_f32 } else { 0.8_f32 };
    let sr = RATE as f32;
    let tau = std::f32::consts::TAU;
    const ATTACK_S: f32 = 0.009;
    const FLOOR_GAIN: f32 = 0.00001;
    const STOP_S: f32 = 1.7;
    // Scale raw `v2.js` sum (~0.0805 common, ~0.0969 rare) into unit headroom
    // while preserving the exact common-to-rare loudness ratio (0.83 : 1.00).
    const HEADROOM_SCALE: f32 = 10.0;

    for (idx, &hz) in notes.iter().enumerate() {
        let start_s = idx as f32 * 0.014;
        let start_i = (start_s * sr).round() as usize;
        let stop_i = ((start_s + STOP_S) * sr).round() as usize;
        let end_i = stop_i.min(n);
        let peak_i = 0.058 / (idx as f32 + 1.0);
        let ramp_span = (decay_s - ATTACK_S).max(0.001);
        let ratio = FLOOR_GAIN / peak_i;

        for (offset, slot) in buf.iter_mut().enumerate().take(end_i).skip(start_i) {
            let t = (offset - start_i) as f32 / sr;
            let env = if t < ATTACK_S {
                0.0001 + (peak_i - 0.0001) * (t / ATTACK_S)
            } else if t < decay_s {
                peak_i * ratio.powf((t - ATTACK_S) / ramp_span)
            } else {
                // Smoothly taper the tiny 1e-5 floor down to zero before stop.
                let tail = ((STOP_S - t) / (STOP_S - decay_s).max(0.05)).clamp(0.0, 1.0);
                FLOOR_GAIN * tail
            };
            *slot += (tau * hz * t).sin() * env * HEADROOM_SCALE;
        }
    }
}

fn apply_biquad_lowpass(buf: &mut [f32], fc: f32) {
    let w0 = std::f32::consts::TAU * fc / RATE as f32;
    let alpha = w0.sin() / std::f32::consts::SQRT_2;
    let cos_w0 = w0.cos();
    let a0 = 1.0 + alpha;
    let b0 = (1.0 - cos_w0) * 0.5 / a0;
    let b1 = (1.0 - cos_w0) / a0;
    let b2 = b0;
    let a1 = (-2.0 * cos_w0) / a0;
    let a2 = (1.0 - alpha) / a0;
    let (mut x1, mut x2, mut y1, mut y2) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
    for s in buf.iter_mut() {
        let x0 = *s;
        let y0 = b0 * x0 + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
        *s = y0;
        x2 = x1;
        x1 = x0;
        y2 = y1;
        y1 = y0;
    }
}

fn apply_schroeder_reverb(buf: &mut [f32], wet: f32, decay: f32, lp_hz: f32) {
    let n = buf.len();
    let sr = RATE as f32;
    let mut acc = vec![0.0_f32; n];
    for (d_s, g) in [
        (0.0297_f32, 0.82_f32),
        (0.0371, 0.78),
        (0.0411, 0.75),
        (0.0437, 0.72),
    ] {
        let delay = (sr * d_s) as usize;
        let gain = decay * g;
        let mut y = vec![0.0_f32; n];
        for i in 0..n {
            let val = if i >= delay { buf[i - delay] } else { 0.0 };
            let fb = if i >= delay { y[i - delay] } else { 0.0 };
            y[i] = val + gain * fb;
            acc[i] += y[i] * 0.25;
        }
    }
    apply_biquad_lowpass(&mut acc, lp_hz);
    for (d_s, gain) in [(0.0051_f32, 0.55_f32), (0.0017, 0.48)] {
        let delay = (sr * d_s) as usize;
        let mut y = vec![0.0_f32; n];
        for i in 0..n {
            let xd = if i >= delay { acc[i - delay] } else { 0.0 };
            let yd = if i >= delay { y[i - delay] } else { 0.0 };
            y[i] = -gain * acc[i] + xd + gain * yd;
        }
        acc = y;
    }
    for i in 0..n {
        buf[i] = buf[i] * (1.0 - wet) + acc[i] * wet;
    }
}

/// Deterministic approximate Gaussian sample (`mean=0, std=1`) via Box-Muller on xorshift32.
fn next_gauss(state: &mut u32) -> f32 {
    let u1 = next_u01(state).clamp(1e-6, 1.0 - 1e-6);
    let u2 = next_u01(state);
    (-2.0 * u1.ln()).sqrt() * (std::f32::consts::TAU * u2).cos()
}

fn next_u01(state: &mut u32) -> f32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    x as f32 / u32::MAX as f32
}
