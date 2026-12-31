//! Beat-matched blends (ADR-0017): both songs are bent to one tempo and meet on the beat. The web page sends where
//! ([`BlendPlan`]); here is what the decoder thread needs to do it: playback at a slightly different speed (pitch
//! follows, at most 3 %) and the levels, with the bass changing hands halfway. The browser player does the same in
//! `client/src/audio/beatMatch.ts`; here positions are exact, so nothing has to be lined up by ear.

use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::OnceLock;

use crate::dsp::{BandKind, EqBand, EqPlan, Equalizer};
use crate::types::BlendPlan;

/// The tempo is bent this slowly, so it can't be heard as a jump (s).
pub const BEND_SEC: f64 = 8.0;
/// Less time than this before the blend: too late to bend.
pub const SHORTEST_BEND_SEC: f64 = 2.0;
/// The next item is opened at its entry point this long before the blend.
pub const PREPARE_SEC: f64 = 30.0;
/// What counts as bass when it changes hands (`BLEND_BASS_HZ` in the web player).
const BASS_HZ: f64 = 180.0;
/// Resonance of a Web Audio low-pass by default (dB).
const BASS_Q: f64 = 1.0;
/// Fastest and slowest playback a plan may ask for.
const RATES: std::ops::RangeInclusive<f64> = 0.9..=1.1;

impl BlendPlan {
    /// The numbers make sense (they come from the page).
    pub fn usable(&self) -> bool {
        [self.out_start_sec, self.in_start_sec]
            .iter()
            .all(|s| s.is_finite() && *s >= 0.0)
            && (0.5..=60.0).contains(&self.length_sec)
            && (0.1..=5.0).contains(&self.beat_sec)
            && RATES.contains(&self.out_rate)
            && RATES.contains(&self.in_rate)
    }
}

/// Filter taps on each side of a sample.
const HALF: usize = 32;
const TAPS: usize = 2 * HALF;
const PHASES: usize = 512;
/// Off a whole sample at normal speed: played this much faster until the next one, then samples pass unchanged.
const SETTLE: f64 = 1e-4;

/// Windowed-sinc filters for `PHASES` positions between two samples (and the next sample, to interpolate to).
fn filters() -> &'static [[f32; TAPS]] {
    static TABLE: OnceLock<Vec<[f32; TAPS]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        (0..=PHASES)
            .map(|phase| {
                let frac = phase as f64 / PHASES as f64;
                let mut taps = [0.0f64; TAPS];
                for (i, tap) in taps.iter_mut().enumerate() {
                    // Distance of this sample from the point asked for.
                    let x = i as f64 - (HALF as f64 - 1.0) - frac;
                    let sinc = if x.abs() < 1e-12 {
                        1.0
                    } else {
                        (PI * x).sin() / (PI * x)
                    };
                    let w = PI * x / HALF as f64;
                    let window = if x.abs() >= HALF as f64 {
                        0.0
                    } else {
                        0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos()
                    };
                    *tap = sinc * window;
                }
                let sum: f64 = taps.iter().sum();
                taps.map(|t| (t / sum) as f32)
            })
            .collect()
    })
}

/// A speed change along the item: from one rate to another over a stretch of it (in the item's own frames).
#[derive(Debug, Clone, Copy)]
struct Ramp {
    from: f64,
    to: f64,
    start: f64,
    len: f64,
}

impl Ramp {
    fn at(&self, pos: f64) -> f64 {
        let p = if self.len > 0.0 {
            ((pos - self.start) / self.len).clamp(0.0, 1.0)
        } else {
            f64::from(u8::from(pos >= self.start))
        };
        self.from + (self.to - self.from) * p
    }
}

/// Plays interleaved floats at a changing speed. At normal speed on a whole sample they pass unchanged.
#[derive(Debug)]
pub struct Varispeed {
    channels: usize,
    buf: Vec<f32>,
    /// The item's frame `buf` begins with.
    base: u64,
    /// Where in the item the next frame out comes from.
    pos: f64,
    ramp: Ramp,
    /// Not needed any more once the item is back at its own speed.
    releasing: bool,
}

impl Varispeed {
    /// For an item whose next frame is `frame`; `pos` (≥ `frame`) is where to begin, at `rate`.
    pub fn new(channels: usize, frame: u64, pos: f64, rate: f64) -> Self {
        Self {
            channels: channels.max(1),
            buf: Vec::new(),
            base: frame,
            pos: pos.max(frame as f64),
            ramp: Ramp {
                from: rate,
                to: rate,
                start: 0.0,
                len: 0.0,
            },
            releasing: false,
        }
    }

    /// The item's position (its own frames, with a fraction).
    pub fn pos(&self) -> f64 {
        self.pos
    }

    /// The item's frame that is pushed next.
    pub fn fed(&self) -> u64 {
        self.base + (self.buf.len() / self.channels) as u64
    }

    /// Bends to `rate` over `len` frames of the item, from `start` on (or from here, if that has gone by).
    pub fn bend(&mut self, rate: f64, start: f64, len: f64) {
        self.ramp = Ramp {
            from: self.ramp.at(self.pos),
            to: rate,
            start: start.max(self.pos),
            len: len.max(0.0),
        };
        self.releasing = false;
    }

    /// Bends back to normal speed, for good.
    pub fn release(&mut self, start: f64, len: f64) {
        self.bend(1.0, start, len);
        self.releasing = true;
    }

    /// Released, and back at normal speed on a whole sample: it can be taken out with [`Self::rest`].
    pub fn done(&self) -> bool {
        self.releasing && self.pos >= self.ramp.start + self.ramp.len && self.pos.fract() == 0.0
    }

    /// Takes the item's next frames.
    pub fn push(&mut self, input: &[f32]) {
        self.buf.extend_from_slice(input);
    }

    /// Appends what can be played by now to `out`, stopping where the item reaches `until`.
    pub fn pull(&mut self, until: f64, out: &mut Vec<f32>) {
        let filters = filters();
        let ch = self.channels;
        let end = self.fed();
        while self.pos < until && !self.done() {
            let whole = self.pos.floor();
            let frac = self.pos - whole;
            let at = whole as u64;
            if at + HALF as u64 >= end {
                break;
            }
            let rate = self.ramp.at(self.pos);
            // A bend that ended at normal speed goes on to the next whole sample.
            let settling = rate == 1.0 && frac != 0.0;
            if frac == 0.0 {
                let i = (at - self.base) as usize * ch;
                out.extend_from_slice(&self.buf[i..i + ch]);
            } else {
                self.interpolate(at, frac, filters, out);
            }
            self.pos = if settling && frac + 1.0 + SETTLE >= 2.0 {
                whole + 2.0
            } else if settling {
                self.pos + 1.0 + SETTLE
            } else {
                self.pos + rate
            };
        }
        self.forget();
    }

    fn interpolate(&self, at: u64, frac: f64, filters: &[[f32; TAPS]], out: &mut Vec<f32>) {
        let phase = frac * PHASES as f64;
        let (a, part) = (phase as usize, phase.fract() as f32);
        let (low, high) = (&filters[a], &filters[a + 1]);
        let ch = self.channels;
        // Samples before the first one kept count as silence.
        let missing = (self.base + HALF as u64 - 1).saturating_sub(at) as usize;
        let first = (at + missing as u64 + 1 - HALF as u64 - self.base) as usize * ch;
        let from = out.len();
        out.resize(from + ch, 0.0);
        let frames = self.buf[first..].chunks_exact(ch);
        for ((l, h), frame) in low.iter().zip(high).skip(missing).zip(frames) {
            let tap = l + (h - l) * part;
            for (sum, sample) in out[from..].iter_mut().zip(frame) {
                *sum += tap * sample;
            }
        }
    }

    /// Drops frames no longer needed.
    fn forget(&mut self) {
        let keep = (self.pos as u64).saturating_sub(HALF as u64);
        let frames = self.buf.len() / self.channels;
        let drop = (keep.saturating_sub(self.base) as usize).min(frames);
        if drop >= 4096 {
            self.buf.drain(..drop * self.channels);
            self.base += drop as u64;
        }
    }

    /// The end of the item: appends the frames still held back.
    pub fn flush(&mut self, out: &mut Vec<f32>) {
        let end = self.fed();
        self.buf
            .resize(self.buf.len() + (HALF + 1) * self.channels, 0.0);
        self.pull(end as f64, out);
        if self.done() {
            let from = (self.pos as u64).min(end) - self.base;
            let to = end - self.base;
            out.extend_from_slice(
                &self.buf[from as usize * self.channels..to as usize * self.channels],
            );
        }
        self.buf.clear();
        self.base = end;
        self.pos = end as f64;
    }

    /// Once [`Self::done`]: the frames held back, unchanged; what follows needs no `Varispeed`.
    pub fn rest(self, out: &mut Vec<f32>) {
        let from = (self.pos as u64).saturating_sub(self.base) as usize * self.channels;
        if let Some(rest) = self.buf.get(from..) {
            out.extend_from_slice(rest);
        }
    }
}

/// Levels of both items, for the whole sound and for its bass.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Levels {
    out: f64,
    out_bass: f64,
    inc: f64,
    inc_bass: f64,
}

fn rise(x: f64) -> f64 {
    (FRAC_PI_2 * x.clamp(0.0, 1.0)).sin()
}

/// Everything above the bass overlaps for the whole blend; the bass changes hands within one beat halfway (two
/// basslines at once sound muddy). `blendLevels` in the web player.
fn levels(progress: f64, beats: f64) -> Levels {
    let p = progress.clamp(0.0, 1.0);
    let (out, inc) = (rise(2.0 - 2.0 * p), rise(2.0 * p));
    // Both at full level halfway would clip.
    let both = out.hypot(inc);
    let swap = ((p - 0.5) * beats + 0.5).clamp(0.0, 1.0);
    Levels {
        out: out / both,
        out_bass: rise(1.0 - swap),
        inc: inc / both,
        inc_bass: rise(swap),
    }
}

/// Mixes the two items of a blend.
pub struct Handover {
    beats: f64,
    out_bass: Equalizer,
    inc_bass: Equalizer,
    out_low: Vec<f32>,
    inc_low: Vec<f32>,
}

impl Handover {
    /// For a blend by `plan` on a device at `rate`.
    pub fn new(plan: &BlendPlan, rate: u32) -> Self {
        let bass = EqPlan::new(
            &[EqBand {
                kind: BandKind::Lowpass,
                frequency_hz: BASS_HZ,
                gain_db: 0.0,
                q: BASS_Q,
                enabled: true,
            }],
            rate,
        );
        let mut filter = Equalizer::default();
        filter.set_plan(bass);
        Self {
            beats: plan.length_sec / plan.beat_sec,
            out_bass: filter,
            inc_bass: filter,
            out_low: Vec::new(),
            inc_low: Vec::new(),
        }
    }

    /// Mixes `incoming` into `out` (as long); the blend is `len` frames long and `pos` of them are done.
    pub fn mix(&mut self, out: &mut [f32], incoming: &[f32], channels: usize, pos: u64, len: u64) {
        self.out_low.clear();
        self.out_low.extend_from_slice(out);
        self.out_bass.process(&mut self.out_low, channels);
        self.inc_low.clear();
        self.inc_low.extend_from_slice(incoming);
        self.inc_bass.process(&mut self.inc_low, channels);
        let ch = channels.max(1);
        for (i, frame) in out.chunks_exact_mut(ch).enumerate() {
            let l = levels((pos + i as u64) as f64 / len.max(1) as f64, self.beats);
            let (go, gi) = (l.out as f32, l.inc as f32);
            let (bo, bi) = ((l.out_bass - l.out) as f32, (l.inc_bass - l.inc) as f32);
            for (c, s) in frame.iter_mut().enumerate() {
                let k = i * ch + c;
                *s = *s * go + self.out_low[k] * bo + incoming[k] * gi + self.inc_low[k] * bi;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;

    fn sine(hz: f64, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let v = (std::f64::consts::TAU * hz * i as f64 / RATE).sin() as f32 * 0.5;
                [v, -v]
            })
            .collect()
    }

    /// Runs all of `input` through in blocks of `block` frames.
    fn play(v: &mut Varispeed, input: &[f32], block: usize) -> Vec<f32> {
        let mut out = Vec::new();
        for chunk in input.chunks(block * 2) {
            v.push(chunk);
            v.pull(f64::INFINITY, &mut out);
        }
        out
    }

    #[test]
    fn normal_speed_changes_nothing() {
        let input = sine(997.0, 5_000);
        let mut v = Varispeed::new(2, 0, 0.0, 1.0);
        // A bend far ahead keeps it in the path.
        v.bend(1.03, 1e9, 10.0);
        let mut out = play(&mut v, &input, 333);
        assert_eq!(out.len() / 2, 5_000 - HALF, "holds back the filter's reach");
        v.flush(&mut out);
        assert_eq!(out, input);
    }

    #[test]
    fn a_bent_song_is_where_it_should_be_and_clean() {
        for hz in [440.0, 10_000.0] {
            let input = sine(hz, 48_000 * 3);
            let mut v = Varispeed::new(2, 0, 0.0, 1.0);
            v.bend(1.03, 24_000.0, 48_000.0);
            let (mut out, mut at) = (Vec::new(), Vec::new());
            for chunk in input.chunks(2 * 1_024) {
                v.push(chunk);
                // One frame at a time, to know where each came from.
                loop {
                    let (pos, before) = (v.pos(), out.len());
                    v.pull(pos + 0.5, &mut out);
                    if out.len() == before {
                        break;
                    }
                    at.push(pos);
                }
            }
            let worst = at
                .iter()
                .enumerate()
                .skip(200)
                .map(|(i, pos)| {
                    let ideal = (std::f64::consts::TAU * hz * pos / RATE).sin() * 0.5;
                    (f64::from(out[2 * i]) - ideal).abs()
                })
                .fold(0.0, f64::max);
            assert!(worst < 1e-4, "{hz} Hz: off by {worst}");
            let last = at.len() - 1;
            assert!((at[last] - at[last - 1] - 1.03).abs() < 1e-9);
        }
    }

    #[test]
    fn it_settles_on_a_whole_sample_and_hands_over_untouched() {
        let input: Vec<f32> = (0..60_000).flat_map(|i| [i as f32, -(i as f32)]).collect();
        let mut v = Varispeed::new(2, 100, 100.4, 0.97);
        v.release(2_000.0, 9_600.0);
        let mut out = Vec::new();
        let mut fed = 200;
        while !v.done() {
            v.push(&input[fed..fed + 2_000]);
            fed += 2_000;
            v.pull(f64::INFINITY, &mut out);
        }
        let pos = v.pos();
        assert_eq!(pos.fract(), 0.0);
        assert!(pos < 11_600.0 + 11_000.0, "settled within 0.25 s: {pos}");
        // Nothing jumped on the way there.
        for w in out.as_chunks::<2>().0[80..].windows(2) {
            let step = w[1][0] - w[0][0];
            assert!((0.96..=1.01).contains(&step), "step {step}");
        }
        let mut rest = Vec::new();
        v.rest(&mut rest);
        assert_eq!(rest, input[pos as usize * 2..fed]);
        assert_eq!(rest.len() / 2, fed / 2 - pos as usize);
    }

    #[test]
    fn the_end_of_a_bent_item_is_played() {
        let input = sine(440.0, 10_000);
        let mut v = Varispeed::new(2, 0, 0.0, 1.02);
        let mut out = play(&mut v, &input, 1_000);
        v.flush(&mut out);
        let frames = out.len() as f64 / 2.0;
        assert!((frames - 10_000.0 / 1.02).abs() < 2.0, "{frames}");
    }

    #[test]
    fn it_stops_where_it_is_told_to() {
        let mut v = Varispeed::new(1, 0, 0.0, 1.01);
        v.push(&vec![0.1; 5_000]);
        let mut out = Vec::new();
        v.pull(1_000.0, &mut out);
        assert!((1_000.0..1_001.01).contains(&v.pos()), "{}", v.pos());
        assert_eq!(out.len(), (1_000.0f64 / 1.01).ceil() as usize);
    }

    #[test]
    fn levels_match_the_web_player() {
        let start = levels(0.0, 16.0);
        assert_eq!(
            (start.out, start.out_bass, start.inc, start.inc_bass),
            (1.0, 1.0, 0.0, 0.0)
        );
        let end = levels(1.0, 16.0);
        assert!(end.out.abs() < 1e-12 && end.out_bass.abs() < 1e-12);
        assert!((end.inc - 1.0).abs() < 1e-12 && (end.inc_bass - 1.0).abs() < 1e-12);
        // One beat before and after the middle the bass belongs to one song alone.
        let (before, after) = (
            levels(0.5 - 1.0 / 16.0, 16.0),
            levels(0.5 + 1.0 / 16.0, 16.0),
        );
        assert_eq!((before.out_bass, before.inc_bass), (1.0, 0.0));
        assert_eq!((after.inc_bass, after.out_bass), (1.0, 0.0));
        for i in 0..=100 {
            let l = levels(f64::from(i) / 100.0, 16.0);
            assert!((l.out.hypot(l.inc) - 1.0).abs() < 1e-9);
            assert!((l.out_bass.hypot(l.inc_bass) - 1.0).abs() < 1e-9);
        }
    }

    #[test]
    fn nonsense_plans_are_refused() {
        let good = BlendPlan {
            out_start_sec: 100.0,
            in_start_sec: 5.0,
            length_sec: 8.0,
            out_rate: 1.02,
            in_rate: 0.98,
            beat_sec: 0.5,
        };
        assert!(good.usable());
        for bad in [
            BlendPlan {
                out_start_sec: f64::NAN,
                ..good
            },
            BlendPlan {
                in_start_sec: -1.0,
                ..good
            },
            BlendPlan {
                length_sec: 0.0,
                ..good
            },
            BlendPlan {
                out_rate: 2.0,
                ..good
            },
            BlendPlan {
                in_rate: 0.0,
                ..good
            },
            BlendPlan {
                beat_sec: 0.0,
                ..good
            },
        ] {
            assert!(!bad.usable(), "{bad:?}");
        }
    }
}
