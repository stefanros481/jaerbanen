//! Generates every sound of the game as mono samples; no audio files and no Bevy types.
//! Loops start and end so that they repeat without a click, one-shots fade to silence.
//! `TRAIN_SIM_SOUNDS=<dir> cargo run` writes them all as WAV files to listen to one by one.

use std::f32::consts::{SQRT_2, TAU};
use std::path::Path;

pub const SAMPLE_RATE: u32 = 44_100;
const RATE: f32 = SAMPLE_RATE as f32;

/// Loudest sample of a finished clip.
pub const PEAK: f32 = 0.9;
/// Overlap that hides the seam of a noise loop (s).
const CROSSFADE: f32 = 0.25;
/// Every one-shot fades in and out over this time (s).
const EDGE: f32 = 0.002;

/// Time between the two axles of a bogie on a rail joint, one clip each (s).
pub const JOINT_GAPS: [f32; 5] = [0.08, 0.12, 0.18, 0.28, 0.45];

/// Small deterministic noise generator (xorshift), uniform in -1..1.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

/// Second-order filter (coefficients from the RBJ audio cookbook).
#[derive(Clone, Copy)]
struct Filter {
    b: [f32; 3],
    a: [f32; 2],
    x: [f32; 2],
    y: [f32; 2],
}

impl Filter {
    fn new(b: [f32; 3], a: [f32; 3]) -> Self {
        Self {
            b: b.map(|v| v / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    fn low_pass(freq: f32) -> Self {
        let (sin, cos) = (TAU * freq / RATE).sin_cos();
        let alpha = sin / SQRT_2;
        let k = 1.0 - cos;
        Self::new(
            [k / 2.0, k, k / 2.0],
            [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
        )
    }

    fn high_pass(freq: f32) -> Self {
        let (sin, cos) = (TAU * freq / RATE).sin_cos();
        let alpha = sin / SQRT_2;
        let k = 1.0 + cos;
        Self::new(
            [k / 2.0, -k, k / 2.0],
            [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
        )
    }

    /// Passes a band around `freq`; the higher `q`, the narrower.
    fn band_pass(freq: f32, q: f32) -> Self {
        let (sin, cos) = (TAU * freq / RATE).sin_cos();
        let alpha = sin / (2.0 * q);
        Self::new([alpha, 0.0, -alpha], [1.0 + alpha, -2.0 * cos, 1.0 - alpha])
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

fn samples(seconds: f32) -> usize {
    (seconds * RATE).round() as usize
}

/// Removes any constant offset and scales the loudest sample to `PEAK`.
fn finish(mut clip: Vec<f32>) -> Vec<f32> {
    let mean = clip.iter().sum::<f32>() / clip.len() as f32;
    let peak = clip.iter().fold(0.0_f32, |m, s| m.max((s - mean).abs()));
    for s in &mut clip {
        *s = (*s - mean) * PEAK / peak;
    }
    clip
}

/// Finishes a one-shot, forcing silence at both ends.
fn finish_shot(clip: Vec<f32>) -> Vec<f32> {
    let mut clip = finish(clip);
    let (n, edge) = (clip.len(), samples(EDGE));
    for i in 0..edge {
        let gain = i as f32 / edge as f32;
        clip[i] *= gain;
        clip[n - 1 - i] *= gain;
    }
    clip
}

/// Sum of sines, given as (frequency, amplitude). Frequencies are rounded so that each
/// completes a whole number of cycles in the loop.
fn tone_loop(seconds: f32, partials: &[(f32, f32)]) -> Vec<f32> {
    let n = samples(seconds);
    let mut out = vec![0.0; n];
    for (k, &(freq, amp)) in partials.iter().enumerate() {
        let cycles = (freq * seconds).round();
        // Spread phases, so that the partials do not all peak together.
        let phase = k as f32 * 2.4;
        for (i, s) in out.iter_mut().enumerate() {
            *s += amp * (TAU * cycles * i as f32 / n as f32 + phase).sin();
        }
    }
    out
}

/// Loop of noise shaped by `shape`, with the end cross-faded into the beginning.
fn noise_loop(seconds: f32, seed: u32, mut shape: impl FnMut(f32) -> f32) -> Vec<f32> {
    let (n, fade) = (samples(seconds), samples(CROSSFADE));
    let mut noise = Noise(seed);
    // Let the filters settle first.
    for _ in 0..samples(0.1) {
        shape(noise.next());
    }
    let raw: Vec<f32> = (0..n + fade).map(|_| shape(noise.next())).collect();
    let mut out = raw[..n].to_vec();
    for i in 0..fade {
        let (sin, cos) = (i as f32 / fade as f32 * TAU / 4.0).sin_cos();
        out[i] = raw[i] * sin + raw[n + i] * cos;
    }
    out
}

/// Slow swell between `1 - depth` and 1, completing whole `cycles` over the loop.
fn wobble(clip: &mut [f32], cycles: f32, depth: f32) {
    let n = clip.len() as f32;
    for (i, s) in clip.iter_mut().enumerate() {
        let swing = 0.5 + 0.5 * (TAU * cycles * i as f32 / n).sin();
        *s *= 1.0 - depth * swing;
    }
}

/// Transformer hum: harmonics of the 16 2/3 Hz Norwegian railway supply.
pub fn hum() -> Vec<f32> {
    let f = 50.0 / 3.0;
    finish(tone_loop(
        3.0,
        &[
            (2.0 * f, 0.5),
            (4.0 * f, 0.3),
            (6.0 * f, 0.6),
            (10.0 * f, 0.3),
            (14.0 * f, 0.12),
            (20.0 * f, 0.08),
        ],
    ))
}

/// Main tone of the motor clip, played at its original speed (Hz).
pub const MOTOR_TONE: f32 = 220.0;

/// Traction motor and gears.
pub fn motor() -> Vec<f32> {
    let f = MOTOR_TONE;
    finish(tone_loop(
        2.0,
        &[
            (0.5 * f, 0.35),
            (f, 0.55),
            (f + 3.0, 0.18), // beats slowly against the main tone
            (1.5 * f, 0.18),
            (2.0 * f, 0.25),
            (3.0 * f, 0.12),
            (4.0 * f + 5.0, 0.07),
            (7.0 * f, 0.04),
        ],
    ))
}

/// Wheels on rails, with air rushing past.
pub fn rolling() -> Vec<f32> {
    let mut rumble = Filter::low_pass(180.0);
    let mut roar = Filter::band_pass(420.0, 0.7);
    let mut air = Filter::band_pass(1500.0, 0.5);
    let mut out = noise_loop(4.0, 0x51ab_1e55, |x| {
        3.0 * rumble.run(x) + roar.run(x) + 0.18 * air.run(x)
    });
    wobble(&mut out, 3.0, 0.2);
    finish(out)
}

/// Steady rain: a soft hiss, and drops drumming on a roof, which is what is left in the cab.
pub fn rain() -> Vec<f32> {
    let mut hiss = Filter::high_pass(1600.0);
    let mut soft = Filter::low_pass(6500.0);
    let mut wash = Filter::band_pass(700.0, 0.6);
    let mut drum = Filter::band_pass(320.0, 2.5);
    finish(noise_loop(5.0, 0x7a1d_0b5e, |x| {
        // Now and then a drop that stands out from the others.
        let drop = if x.abs() > 0.9985 { 22.0 * x } else { 0.0 };
        0.5 * soft.run(hiss.run(x)) + 0.5 * wash.run(x) + drum.run(drop)
    }))
}

/// The rubber of the wiper on the glass: low, as little else is left of it in the cab.
pub fn wiper() -> Vec<f32> {
    let mut rub = Filter::band_pass(420.0, 1.2);
    let mut low = Filter::band_pass(170.0, 0.9);
    finish(noise_loop(3.0, 0x3c91_a7d5, |x| {
        0.8 * rub.run(x) + 0.5 * low.run(x)
    }))
}

/// Air and friction of the brakes.
pub fn brake() -> Vec<f32> {
    let mut hiss = Filter::high_pass(1800.0);
    let mut top = Filter::low_pass(7000.0);
    let mut rub = Filter::band_pass(700.0, 1.0);
    finish(noise_loop(3.0, 0xb4a6_e001, |x| {
        0.6 * top.run(hiss.run(x)) + 0.8 * rub.run(x)
    }))
}

/// Metal on metal: a few unrelated high tones over a narrow band of noise.
fn squeal(tones: &[(f32, f32)], seed: u32, wobbles: f32) -> Vec<f32> {
    let mut scrape = Filter::band_pass(tones[0].0, 8.0);
    let noise = noise_loop(3.0, seed, |x| scrape.run(x));
    let mut out = tone_loop(3.0, tones);
    for (s, x) in out.iter_mut().zip(noise) {
        *s += 0.9 * x;
    }
    wobble(&mut out, wobbles, 0.55);
    finish(out)
}

/// Brakes at walking pace.
pub fn brake_squeal() -> Vec<f32> {
    squeal(
        &[(2150.0, 0.35), (2790.0, 0.16), (3480.0, 0.08)],
        0x5c4e_a100,
        7.0,
    )
}

/// Flanges in a curve taken too fast.
pub fn curve_squeal() -> Vec<f32> {
    squeal(
        &[(1240.0, 0.35), (1870.0, 0.2), (2660.0, 0.08)],
        0xf1a9_6e00,
        4.0,
    )
}

/// Wheels that spin or slide on wet rails: a harsh rub that judders ten times a second.
pub fn slip() -> Vec<f32> {
    let mut rub = Filter::band_pass(620.0, 2.5);
    let mut scrape = Filter::band_pass(1650.0, 5.0);
    let mut out = noise_loop(3.0, 0x7a3e_5119, |x| rub.run(x) + 0.7 * scrape.run(x));
    wobble(&mut out, 30.0, 0.75);
    finish(out)
}

/// Adds a dull knock at `start` seconds: a falling low tone and a short burst of noise.
fn knock(out: &mut [f32], start: f32, freq: f32, decay: f32, gain: f32) {
    let mut noise = Noise(0x0dd_ba11);
    let mut click = Filter::band_pass(900.0, 0.8);
    let mut phase = 0.0;
    for (i, s) in out.iter_mut().skip(samples(start)).enumerate() {
        let t = i as f32 / RATE;
        phase += TAU * freq * (1.0 + 0.6 * (-t / 0.02).exp()) / RATE;
        *s += gain * phase.sin() * (-t / decay).exp();
        *s += gain * 1.2 * click.run(noise.next()) * (-t / (decay * 0.3)).exp();
    }
}

/// "Da-dum" of one bogie on a rail joint, its axles `gap` seconds apart.
pub fn joint(gap: f32) -> Vec<f32> {
    let mut out = vec![0.0; samples(gap + 0.3)];
    knock(&mut out, 0.0, 85.0, 0.05, 1.0);
    knock(&mut out, gap, 78.0, 0.05, 0.85);
    finish_shot(out)
}

/// Air escaping as the brakes come off.
pub fn release() -> Vec<f32> {
    let mut noise = Noise(0xa1b2_c3d4);
    let mut high = Filter::high_pass(1500.0);
    let mut low = Filter::low_pass(6500.0);
    finish_shot(
        (0..samples(1.2))
            .map(|i| {
                let t = i as f32 / RATE;
                let envelope = (t / 0.03).min(1.0) * (-t / 0.28).exp();
                low.run(high.run(noise.next())) * envelope
            })
            .collect(),
    )
}

/// Notes one after the other as (start, frequency); each rings on over the next.
fn bells(seconds: f32, notes: &[(f32, f32)]) -> Vec<f32> {
    let mut out = vec![0.0; samples(seconds)];
    for &(start, freq) in notes {
        for (i, s) in out.iter_mut().skip(samples(start)).enumerate() {
            let t = i as f32 / RATE;
            let attack = (t / 0.005).min(1.0);
            for (n, amp, decay) in [(1.0, 1.0, 0.35), (2.0, 0.3, 0.2), (3.01, 0.12, 0.1)] {
                *s += attack * amp * (TAU * freq * n * t).sin() * (-t / decay).exp();
            }
        }
    }
    finish_shot(out)
}

/// Two falling notes before the doors move.
pub fn chime() -> Vec<f32> {
    bells(1.6, &[(0.0, 783.99), (0.4, 622.25)])
}

/// Three notes before an announcement.
pub fn gong() -> Vec<f32> {
    bells(1.5, &[(0.0, 659.26), (0.28, 493.88), (0.56, 739.99)])
}

/// Doors reaching the end of their travel.
pub fn door() -> Vec<f32> {
    let mut out = vec![0.0; samples(0.45)];
    knock(&mut out, 0.0, 140.0, 0.045, 1.0);
    knock(&mut out, 0.07, 110.0, 0.03, 0.45);
    finish_shot(out)
}

/// Two-tone horn, high then low.
pub fn horn() -> Vec<f32> {
    let n = samples(1.6);
    let mut out = vec![0.0; n];
    for (start, end, freq) in [(0.0, 0.62, 370.0), (0.56, 1.6, 311.0)] {
        for (i, s) in out.iter_mut().enumerate() {
            let t = i as f32 / RATE;
            if !(start..end).contains(&t) {
                continue;
            }
            let envelope = ((t - start) / 0.05).min(1.0) * ((end - t) / 0.12).min(1.0);
            // Slightly detuned pairs of harmonics give the brassy edge.
            for h in 1..=8 {
                let h = h as f32;
                let phase = TAU * freq * h * t;
                *s += envelope * (phase.sin() + 0.5 * (phase * 1.004).sin()) / h.powf(1.1);
            }
        }
    }
    finish_shot(out)
}

/// The train running into a buffer stop.
pub fn buffer() -> Vec<f32> {
    let mut out = vec![0.0; samples(1.0)];
    knock(&mut out, 0.0, 48.0, 0.18, 1.0);
    knock(&mut out, 0.02, 190.0, 0.06, 0.5);
    knock(&mut out, 0.16, 60.0, 0.1, 0.35);
    finish_shot(out)
}

/// Air pushed aside as the fronts of two trains meet: a hiss that dies away, and a deeper
/// rumble that comes a little later and lasts longer.
pub fn rush() -> Vec<f32> {
    let mut noise = Noise(0x3a55_1e77);
    let mut air = Filter::band_pass(650.0, 0.6);
    let mut soft = Filter::low_pass(2000.0);
    let mut rumble = Filter::band_pass(170.0, 0.6);
    let seconds = 1.8;
    finish_shot(
        (0..samples(seconds))
            .map(|i| {
                let t = i as f32 / RATE;
                let swell = |attack: f32, decay: f32| {
                    let rise = (t / attack).min(1.0);
                    rise * rise * (3.0 - 2.0 * rise) * (-t / decay).exp()
                };
                let x = noise.next();
                let out = soft.run(air.run(x)) * swell(0.06, 0.3)
                    + 1.6 * rumble.run(x) * swell(0.12, 0.45);
                out * ((seconds - t) / 0.3).min(1.0)
            })
            .collect(),
    )
}

/// Two rising notes in the cab: the next signal calls for braking.
pub fn caution() -> Vec<f32> {
    bells(1.2, &[(0.0, 880.0), (0.16, 1174.66)])
}

/// Short beep in the cab, repeated while speeding.
pub fn speeding() -> Vec<f32> {
    let n = samples(0.22);
    let clip = (0..n)
        .map(|i| {
            let t = i as f32 / RATE;
            let envelope = (t / 0.01).min(1.0) * ((n - 1 - i) as f32 / RATE / 0.03).min(1.0);
            envelope * ((TAU * 1480.0 * t).sin() + 0.3 * (TAU * 2960.0 * t).sin())
        })
        .collect();
    finish_shot(clip)
}

/// All sounds by name, and whether they loop.
pub fn all() -> Vec<(String, Vec<f32>, bool)> {
    let mut out: Vec<(String, Vec<f32>, bool)> = [
        ("hum", hum(), true),
        ("motor", motor(), true),
        ("rolling", rolling(), true),
        ("rain", rain(), true),
        ("wiper", wiper(), true),
        ("brake", brake(), true),
        ("brake_squeal", brake_squeal(), true),
        ("curve_squeal", curve_squeal(), true),
        ("slip", slip(), true),
        ("release", release(), false),
        ("chime", chime(), false),
        ("gong", gong(), false),
        ("door", door(), false),
        ("horn", horn(), false),
        ("buffer", buffer(), false),
        ("rush", rush(), false),
        ("caution", caution(), false),
        ("speeding", speeding(), false),
    ]
    .into_iter()
    .map(|(name, clip, looped)| (name.to_string(), clip, looped))
    .collect();
    for gap in JOINT_GAPS {
        out.push((format!("joint_{:.0}ms", gap * 1000.0), joint(gap), false));
    }
    out
}

/// 16-bit mono WAV file.
fn wav(clip: &[f32]) -> Vec<u8> {
    let data = clip.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend(b"RIFF");
    out.extend((36 + data).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16_u32.to_le_bytes());
    out.extend(1_u16.to_le_bytes()); // PCM
    out.extend(1_u16.to_le_bytes()); // mono
    out.extend(SAMPLE_RATE.to_le_bytes());
    out.extend((SAMPLE_RATE * 2).to_le_bytes());
    out.extend(2_u16.to_le_bytes());
    out.extend(16_u16.to_le_bytes());
    out.extend(b"data");
    out.extend(data.to_le_bytes());
    for s in clip {
        out.extend(((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}

/// Writes every sound to `dir`; loops are repeated so that the seam can be heard.
pub fn write_wavs(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (name, clip, looped) in all() {
        let clip = if looped { clip.repeat(3) } else { clip };
        std::fs::write(dir.join(format!("{name}.wav")), wav(&clip))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Strength of one frequency in a clip (Goertzel).
    fn level(clip: &[f32], freq: f32) -> f32 {
        let w = TAU * freq / RATE;
        let (mut a, mut b) = (0.0_f64, 0.0_f64);
        for &s in clip {
            (a, b) = (s as f64 + 2.0 * (w as f64).cos() * a - b, a);
        }
        let power = a * a + b * b - 2.0 * (w as f64).cos() * a * b;
        (power.max(0.0).sqrt() / clip.len() as f64) as f32
    }

    #[test]
    fn clips_are_audible_without_clipping_or_offset() {
        for (name, clip, _) in all() {
            assert!(
                clip.iter().all(|s| s.is_finite() && s.abs() <= 1.0),
                "{name}"
            );
            let n = clip.len() as f32;
            let rms = (clip.iter().map(|s| s * s).sum::<f32>() / n).sqrt();
            assert!(rms > 0.03, "{name}: rms {rms}");
            let mean = clip.iter().sum::<f32>() / n;
            assert!(mean.abs() < 0.01, "{name}: offset {mean}");
        }
    }

    #[test]
    fn loops_repeat_without_a_click_and_shots_end_in_silence() {
        for (name, clip, looped) in all() {
            let (first, last) = (clip[0], clip[clip.len() - 1]);
            if looped {
                let inside = clip
                    .windows(2)
                    .fold(0.0_f32, |m, w| m.max((w[1] - w[0]).abs()));
                assert!(
                    (first - last).abs() <= inside,
                    "{name}: {first} after {last}"
                );
            } else {
                assert!(first.abs() < 1e-3 && last.abs() < 1e-3, "{name}");
            }
        }
    }

    #[test]
    fn noise_loops_are_equally_loud_across_the_seam() {
        for clip in [rolling(), rain(), wiper()] {
            let rms = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
            let quarter = samples(CROSSFADE);
            let seam = rms(&clip[..quarter]);
            let whole = rms(&clip);
            assert!((0.6..1.5).contains(&(seam / whole)), "{seam} vs {whole}");
        }
    }

    #[test]
    fn motor_is_strongest_at_its_main_tone() {
        let clip = motor();
        let main = level(&clip, MOTOR_TONE);
        for f in [55.0, 110.0, 330.0, 440.0, 660.0, 1000.0] {
            assert!(main > level(&clip, f), "{f} Hz is louder");
        }
    }

    #[test]
    fn squeals_are_high_and_rolling_is_low() {
        let band = |clip: &[f32], lo: usize, hi: usize| -> f32 {
            (lo..hi).step_by(37).map(|f| level(clip, f as f32)).sum()
        };
        let clip = rolling();
        assert!(band(&clip, 40, 500) > 3.0 * band(&clip, 2000, 2460));
        let clip = brake_squeal();
        assert!(level(&clip, 2150.0) > 10.0 * level(&clip, 300.0));
    }

    #[test]
    fn joint_has_two_knocks_at_the_given_distance() {
        for gap in JOINT_GAPS {
            let clip = joint(gap);
            let energy = |t: f32| -> f32 {
                let i = samples(t);
                clip[i..i + samples(0.02)].iter().map(|s| s * s).sum()
            };
            assert!(energy(gap) > 2.0 * energy(gap - 0.025), "gap {gap}");
        }
    }

    #[test]
    fn the_rush_swells_and_dies_away_without_a_click() {
        let clip = rush();
        let rms = |from: f32, to: f32| {
            let part = &clip[samples(from)..samples(to)];
            (part.iter().map(|s| s * s).sum::<f32>() / part.len() as f32).sqrt()
        };
        let top = rms(0.05, 0.25);
        assert!(rms(0.0, 0.01) < 0.2 * top, "starts abruptly");
        assert!(rms(1.5, 1.8) < 0.1 * top, "ends abruptly");
        let step = clip
            .windows(2)
            .fold(0.0_f32, |m, w| m.max((w[1] - w[0]).abs()));
        assert!(step < 0.2, "{step}");
    }

    #[test]
    fn wav_header_matches_the_data() {
        let bytes = wav(&[0.0, 1.0, -1.0]);
        assert_eq!(bytes.len(), 44 + 6);
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(bytes[4..8], 42_u32.to_le_bytes());
        assert_eq!(bytes[46..48], 32767_i16.to_le_bytes());
    }
}
