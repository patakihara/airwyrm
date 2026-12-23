//! Playback speed: plays its inner source faster or slower at the same pitch.
//!
//! This is WSOLA. The sound is put out in short hops, each a crossfade from what would follow by itself to the
//! nearest-sounding stretch around the place the speed asks for. It sits after the mixer and its clock, so the
//! clock, the position, a seek and a crossfade all go on counting the music's own frames: only the real time
//! they take changes. At 1x with nothing held back, samples pass through untouched.

use std::num::NonZero;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rodio::Source;

pub const MIN_SPEED: f32 = 0.5;
pub const MAX_SPEED: f32 = 3.0;

/// One hop. Two pitch periods of a low voice.
const HOP_SECS: f64 = 0.016;
/// How far to each side of the place asked for the best match is looked for: a period of a low voice.
const SEARCH_SECS: f64 = 0.013;
/// The first look compares every this many samples at every this many places.
const COARSE: usize = 6;

pub struct StretchSource<S: Source<Item = f32>> {
    inner: S,
    speed: Arc<AtomicU32>,
    channels: usize,
    sample_rate: NonZero<u32>,
    hop: usize,
    search: usize,
    /// What is read of the source and still needed, interleaved, and the same mixed to one channel.
    held: Vec<f32>,
    mono: Vec<f32>,
    /// In frames of `held`: what follows the last sound put out, and where the speed asks to be.
    next: usize,
    ideal: f64,
    out: Vec<f32>,
    out_pos: usize,
    /// Samples of a frame begun by passing straight through, so that stretching starts on a whole frame.
    in_frame: usize,
    ended: bool,
}

impl<S: Source<Item = f32>> StretchSource<S> {
    /// `speed` is an f32's bits.
    pub fn new(inner: S, speed: Arc<AtomicU32>) -> Self {
        let channels = inner.channels().get() as usize;
        let sample_rate = inner.sample_rate();
        let frames = |secs: f64| (secs * sample_rate.get() as f64) as usize;
        Self {
            hop: frames(HOP_SECS).max(COARSE),
            search: frames(SEARCH_SECS).max(COARSE),
            inner,
            speed,
            channels,
            sample_rate,
            held: Vec::new(),
            mono: Vec::new(),
            next: 0,
            ideal: 0.0,
            out: Vec::new(),
            out_pos: 0,
            in_frame: 0,
            ended: false,
        }
    }

    fn fill(&mut self, frames: usize) {
        while self.mono.len() < frames && !self.ended {
            let from = self.held.len();
            for _ in 0..self.channels {
                match self.inner.next() {
                    Some(s) => self.held.push(s),
                    None => {
                        self.ended = true;
                        self.held.truncate(from);
                        return;
                    }
                }
            }
            self.mono.push(self.held[from..].iter().sum());
        }
    }

    /// How alike the hop at `at` is to the one that would follow by itself: 1 is the same.
    fn likeness(&self, at: usize, step: usize) -> f32 {
        let (mut both, mut there) = (0.0f32, 1e-9f32);
        for i in (0..self.hop).step_by(step) {
            let (a, b) = (self.mono[self.next + i], self.mono[at + i]);
            both += a * b;
            there += b * b;
        }
        both / there.sqrt()
    }

    fn best(&self, low: usize, high: usize, step: usize, by: usize) -> usize {
        let mut best = (low, f32::MIN);
        for at in (low..=high).step_by(step) {
            let like = self.likeness(at, by);
            if like > best.1 {
                best = (at, like);
            }
        }
        best.0
    }

    /// The next hop into `out`. False once the source has too little left for one.
    fn stretch(&mut self, speed: f64) -> bool {
        let want = self.ideal as usize;
        self.fill(self.next.max(want + self.search) + self.hop);
        if self.ended {
            return false;
        }
        let low = want.saturating_sub(self.search);
        let high = want + self.search;
        let near = self.best(low, high, COARSE, COARSE);
        let at = self.best(near.saturating_sub(COARSE).max(low), (near + COARSE).min(high), 1, 2);

        self.out.clear();
        self.out_pos = 0;
        for i in 0..self.hop {
            let turn = 0.5 - 0.5 * (std::f32::consts::PI * (i as f32 + 0.5) / self.hop as f32).cos();
            for c in 0..self.channels {
                let old = self.held[(self.next + i) * self.channels + c];
                let new = self.held[(at + i) * self.channels + c];
                self.out.push(old + (new - old) * turn);
            }
        }
        self.next = at + self.hop;
        self.ideal += self.hop as f64 * speed;

        let done = self.next.min((self.ideal as usize).saturating_sub(self.search)).min(self.mono.len());
        self.held.drain(..done * self.channels);
        self.mono.drain(..done);
        self.next -= done;
        self.ideal -= done as f64;
        true
    }

    /// What is held and not yet heard goes out as it is, and stretching starts afresh when it is next asked for.
    fn let_go(&mut self) {
        self.out.clear();
        self.out_pos = 0;
        let from = (self.next * self.channels).min(self.held.len());
        self.out.extend_from_slice(&self.held[from..]);
        self.held.clear();
        self.mono.clear();
        self.next = 0;
        self.ideal = 0.0;
    }
}

impl<S: Source<Item = f32>> Iterator for StretchSource<S> {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        if self.out_pos < self.out.len() {
            self.out_pos += 1;
            return Some(self.out[self.out_pos - 1]);
        }
        let speed = f32::from_bits(self.speed.load(Ordering::Relaxed));
        if speed != 1.0 && self.in_frame == 0 && !self.ended && self.stretch(speed as f64) {
            self.out_pos = 1;
            return Some(self.out[0]);
        }
        if !self.held.is_empty() {
            self.let_go();
            if !self.out.is_empty() {
                self.out_pos = 1;
                return Some(self.out[0]);
            }
        }
        self.in_frame = (self.in_frame + 1) % self.channels;
        self.inner.next()
    }
}

impl<S: Source<Item = f32>> Source for StretchSource<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }
    fn channels(&self) -> NonZero<u16> {
        self.inner.channels()
    }
    fn sample_rate(&self) -> NonZero<u32> {
        self.sample_rate
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}
