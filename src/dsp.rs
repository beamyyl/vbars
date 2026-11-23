//! From samples to bar heights: two FFTs (a long one for the bass, where notes are close
//! together, and a short one for the rest, so it reacts quickly), log-spaced bands, then
//! sensitivity, falling and peaks.

use std::sync::Arc;

use rustfft::{Fft, FftPlanner, num_complex::Complex};

pub const BIG: usize = 4096;
pub const SMALL: usize = 1024;
/// bands centred below this use the long FFT
const BASS_SPLIT: f32 = 280.0;

pub struct Analyzer {
    big: Arc<dyn Fft<f32>>,
    small: Arc<dyn Fft<f32>>,
    win_big: Vec<f32>,
    win_small: Vec<f32>,
    buf: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    /// power per bin, amplitude-normalized (a full-scale sine is 1)
    pow_big: Vec<f32>,
    pow_small: Vec<f32>,
}

fn hann(n: usize) -> Vec<f32> {
    (0..n).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()).collect()
}

impl Analyzer {
    pub fn new() -> Analyzer {
        let mut p = FftPlanner::new();
        let big = p.plan_fft_forward(BIG);
        let small = p.plan_fft_forward(SMALL);
        let scratch_len = big.get_inplace_scratch_len().max(small.get_inplace_scratch_len());
        Analyzer {
            big,
            small,
            win_big: hann(BIG),
            win_small: hann(SMALL),
            buf: vec![Complex::default(); BIG],
            scratch: vec![Complex::default(); scratch_len],
            pow_big: vec![0.0; BIG / 2 + 1],
            pow_small: vec![0.0; SMALL / 2 + 1],
        }
    }

    /// The spectrum of the newest samples (`s` must hold at least BIG).
    pub fn spectrum(&mut self, s: &[f32]) {
        let tail = |n: usize| &s[s.len() - n..];
        for (fft, win, pow, n) in [
            (&self.big, &self.win_big, &mut self.pow_big, BIG),
            (&self.small, &self.win_small, &mut self.pow_small, SMALL),
        ] {
            let buf = &mut self.buf[..n];
            for ((b, &x), &w) in buf.iter_mut().zip(tail(n)).zip(win) {
                *b = Complex::new(x * w, 0.0);
            }
            fft.process_with_scratch(buf, &mut self.scratch);
            // Hann sums to n/2; ×2 for the negative frequencies
            let k = 4.0 / n as f32;
            for (p, c) in pow.iter_mut().zip(buf.iter()) {
                *p = c.norm_sqr() * k * k;
            }
        }
    }

    /// `n` bands from `low` to `high` Hz, log-spaced, as amplitudes. `tilt` lifts the treble by
    /// that many dB per octave above 1 kHz (and lowers the bass by as much below it).
    pub fn bands(&self, out: &mut Vec<f32>, n: usize, rate: f32, low: f32, high: f32, tilt: f32) {
        out.clear();
        let high = high.min(rate / 2.0 - 1.0).max(low * 1.5);
        let ratio = high / low;
        for i in 0..n {
            let f0 = low * ratio.powf(i as f32 / n as f32);
            let f1 = low * ratio.powf((i + 1) as f32 / n as f32);
            let centre = (f0 * f1).sqrt();
            let (pow, size) = if centre < BASS_SPLIT { (&self.pow_big, BIG) } else { (&self.pow_small, SMALL) };
            let df = rate / size as f32;
            let b0 = (f0 / df).ceil() as usize;
            let b1 = ((f1 / df).ceil() as usize).min(pow.len());
            let power = if b1 > b0 {
                pow[b0..b1].iter().sum()
            } else {
                // narrower than a bin: between the two nearest
                let x = centre / df;
                let j = (x as usize).min(pow.len() - 2);
                let t = x - j as f32;
                pow[j] * (1.0 - t) + pow[j + 1] * t
            };
            let gain = 10f32.powf(tilt * (centre / 1000.0).log2() / 20.0);
            out.push(power.sqrt() * gain);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    Linear,
    Sqrt,
    Log,
}

impl Scale {
    pub const ALL: [Scale; 3] = [Scale::Linear, Scale::Sqrt, Scale::Log];

    pub fn name(self) -> &'static str {
        match self {
            Scale::Linear => "linear",
            Scale::Sqrt => "sqrt",
            Scale::Log => "log",
        }
    }

    pub fn parse(s: &str) -> Option<Scale> {
        Scale::ALL.into_iter().find(|x| x.name() == s)
    }

    pub fn apply(self, a: f32) -> f32 {
        match self {
            Scale::Linear => a,
            Scale::Sqrt => a.sqrt(),
            // 60 dB of range
            Scale::Log => ((20.0 * (a.max(1e-9) as f64).log10() as f32 + 60.0) / 60.0).max(0.0),
        }
    }
}

/// Bars that rise quickly, fall with gravity, and leave peaks behind.
#[derive(Default)]
pub struct Motion {
    pub level: Vec<f32>,
    vel: Vec<f32>,
    pub peak: Vec<f32>,
    peak_age: Vec<f32>,
    peak_vel: Vec<f32>,
    /// the loudest recent band, for autosens
    loudest: f32,
}

pub struct MotionParams {
    /// how fast bars go up, per second (higher: snappier)
    pub attack: f32,
    /// screen heights per second², falling
    pub gravity: f32,
    /// seconds a peak stays before it falls
    pub peak_hold: f32,
    pub sens: f32,
    pub autosens: bool,
    /// 0 off; else every bar is at least its neighbour / monstercat per bar away
    pub monstercat: f32,
    /// the quietest sound that still shows, as a scaled value (autosens won't amplify below it)
    pub floor: f32,
}

impl Motion {
    /// Move towards `target` (scaled band values), `dt` seconds on.
    pub fn step(&mut self, target: &mut [f32], dt: f32, p: &MotionParams) {
        let n = target.len();
        if self.level.len() != n {
            // resized: start the new bars where the old ones were, roughly
            let old = std::mem::take(&mut self.level);
            let at = |i: usize| if old.is_empty() { 0.0 } else { old[i * old.len() / n] };
            self.level = (0..n).map(at).collect();
            self.peak = self.level.clone();
            self.vel = vec![0.0; n];
            self.peak_age = vec![0.0; n];
            self.peak_vel = vec![0.0; n];
        }
        // sensitivity
        let gain = if p.autosens {
            let m = target.iter().cloned().fold(0.0, f32::max);
            // up at once, so nothing clips for long; down slowly (half in 4 s), so quiet parts
            // come up without pumping
            self.loudest = if m > self.loudest { m } else { (self.loudest * 0.5f32.powf(dt / 4.0)).max(m) };
            p.sens * 0.9 / self.loudest.max(p.floor)
        } else {
            p.sens
        };
        for t in target.iter_mut() {
            *t *= gain;
        }
        if p.monstercat > 1.0 {
            monstercat(target, p.monstercat);
        }
        let rise = 1.0 - (-p.attack * dt).exp();
        for i in 0..n {
            let t = target[i].clamp(0.0, 1.0);
            let l = &mut self.level[i];
            if t >= *l {
                *l += (t - *l) * rise;
                self.vel[i] = 0.0;
            } else {
                self.vel[i] += p.gravity * dt;
                *l = (*l - self.vel[i] * dt).max(t);
            }
            if *l >= self.peak[i] {
                self.peak[i] = *l;
                self.peak_age[i] = 0.0;
                self.peak_vel[i] = 0.0;
            } else {
                self.peak_age[i] += dt;
                if self.peak_age[i] > p.peak_hold {
                    self.peak_vel[i] += p.gravity * 0.5 * dt;
                    self.peak[i] = (self.peak[i] - self.peak_vel[i] * dt).max(*l);
                }
            }
        }
    }
}

/// cava's monstercat filter: bars fall away from loud ones in slopes, not cliffs.
fn monstercat(v: &mut [f32], k: f32) {
    let n = v.len();
    for i in 0..n {
        let mut d = v[i] / k;
        for j in (0..i).rev() {
            if v[j] >= d {
                break;
            }
            v[j] = d;
            d /= k;
        }
        let mut d = v[i] / k;
        for x in v.iter_mut().skip(i + 1) {
            if *x >= d {
                break;
            }
            *x = d;
            d /= k;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, amp: f32) -> Vec<f32> {
        (0..BIG).map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / 48000.0).sin()).collect()
    }

    #[test]
    fn a_sine_lands_in_its_band() {
        let mut a = Analyzer::new();
        let mut out = vec![];
        for freq in [60.0, 440.0, 5000.0] {
            a.spectrum(&sine(freq, 0.5));
            a.bands(&mut out, 40, 48000.0, 50.0, 12000.0, 0.0);
            let loudest = out.iter().enumerate().max_by(|x, y| x.1.total_cmp(y.1)).unwrap().0;
            let want = ((freq / 50.0f32).ln() / (12000.0f32 / 50.0).ln() * 40.0) as usize;
            assert!(loudest.abs_diff(want) <= 1, "{freq} Hz in band {loudest}, wanted {want}");
            // and about the right size
            assert!((0.3..0.7).contains(&out[loudest]), "{freq} Hz: {}", out[loudest]);
        }
        a.spectrum(&vec![0.0; BIG]);
        a.bands(&mut out, 40, 48000.0, 50.0, 12000.0, 0.0);
        assert!(out.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn falling() {
        let p = MotionParams {
            attack: 1000.0,
            gravity: 4.0,
            peak_hold: 0.5,
            sens: 1.0,
            autosens: false,
            monstercat: 0.0,
            floor: 0.01,
        };
        let mut m = Motion::default();
        m.step(&mut [1.0, 0.5], 0.1, &p);
        assert!(m.level[0] > 0.99);
        // falls, and faster and faster
        m.step(&mut [0.0, 0.5], 0.1, &p);
        let a = 1.0 - m.level[0];
        m.step(&mut [0.0, 0.5], 0.1, &p);
        let b = 1.0 - m.level[0] - a;
        assert!(a > 0.0 && b > a);
        // the peak waits
        assert!(m.peak[0] > 0.99);
        for _ in 0..10 {
            m.step(&mut [0.0, 0.5], 0.1, &p);
        }
        assert_eq!(m.level[0], 0.0);
        assert!(m.peak[0] < 0.99);
    }

    #[test]
    fn monstercat_slopes() {
        let mut v = [0.0, 0.0, 1.0, 0.0];
        monstercat(&mut v, 2.0);
        assert_eq!(v, [0.25, 0.5, 1.0, 0.5]);
    }
}
