//! An audio input to be recorded: a turntable, a mixer or anything else connected to the
//! computer. It does not go through the engine: the file has the input's own sound at its rate.

use crate::output::{self, Sink};
use cpal::{FromSample, SizedSample};
use crossbeam_queue::ArrayQueue;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// Frames the queue holds: 4 s at 96 kHz.
const QUEUE: usize = 4 * 96_000;

/// Two channels of an input, between its stream and who records them.
pub struct Line {
    q: ArrayQueue<[f32; 2]>,
    /// The left channel of the pair, from 0.
    left: usize,
    channels: AtomicU32,
    rate: AtomicU32,
    /// f32 bits.
    gain: AtomicU32,
    peaks: [AtomicU32; 2],
    recording: AtomicBool,
    /// Frames the reader was too slow for.
    lost: AtomicU64,
    error: Arc<Mutex<Option<String>>>,
}

impl Line {
    pub fn new(pair: u8) -> Line {
        Line {
            q: ArrayQueue::new(QUEUE),
            left: 2 * usize::from(pair),
            channels: AtomicU32::new(2),
            rate: AtomicU32::new(48_000),
            gain: AtomicU32::new(1f32.to_bits()),
            peaks: Default::default(),
            recording: AtomicBool::new(false),
            lost: AtomicU64::new(0),
            error: Default::default(),
        }
    }

    pub fn rate(&self) -> u32 {
        self.rate.load(Relaxed)
    }

    /// The recording level.
    pub fn set_gain(&self, gain: f32) {
        self.gain.store(gain.to_bits(), Relaxed);
    }

    /// The loudest samples, left and right, since the last call.
    pub fn take_peaks(&self) -> [f32; 2] {
        [0, 1].map(|k: usize| f32::from_bits(self.peaks[k].swap(0, Relaxed)))
    }

    /// Start or stop keeping the sound for [`Line::take`].
    pub fn set_recording(&self, on: bool) {
        if on {
            while self.q.pop().is_some() {}
            self.lost.store(0, Relaxed);
        }
        self.recording.store(on, Relaxed);
    }

    /// Move the sound so far into `out`; the frames lost since the start.
    pub fn take(&self, out: &mut Vec<[f32; 2]>) -> u64 {
        while let Some(f) = self.q.pop() {
            out.push(f);
        }
        self.lost.load(Relaxed)
    }

    /// Sound as a device's stream hands it over: interleaved, with as many channels as the input
    /// was opened with (two when offline).
    pub fn feed(self: &Arc<Self>, data: &[f32]) {
        self.push(data);
    }

    /// The input is gone.
    pub fn fail(&self, why: &str) {
        if let Ok(mut e) = self.error.lock() {
            *e = Some(why.into());
        }
    }

    /// Why the input stopped, if it did (unplugged, say).
    pub fn error(&self) -> Option<String> {
        self.error.lock().ok()?.clone()
    }
}

impl Sink for Arc<Line> {
    fn begin(&self, rate: u32, channels: u16) -> Result<(), String> {
        if self.left >= usize::from(channels) {
            return Err(format!("it has no channel {}", self.left + 1));
        }
        self.rate.store(rate, Relaxed);
        self.channels.store(channels.into(), Relaxed);
        Ok(())
    }

    fn push<T: SizedSample>(&self, data: &[T])
    where
        f32: FromSample<T>,
    {
        let channels = self.channels.load(Relaxed).max(1) as usize;
        // One channel alone is on both sides.
        let right = (self.left + 1).min(channels - 1);
        let gain = f32::from_bits(self.gain.load(Relaxed));
        let recording = self.recording.load(Relaxed);
        let mut peaks = [0f32; 2];
        for fr in data.chunks_exact(channels) {
            let f = [self.left, right].map(|k| {
                let x = f32::from_sample_(fr[k]) * gain;
                if x.is_finite() { x } else { 0.0 }
            });
            for (p, x) in peaks.iter_mut().zip(f) {
                *p = p.max(x.abs());
            }
            if recording && self.q.push(f).is_err() {
                self.lost.fetch_add(1, Relaxed);
            }
        }
        for (to, p) in self.peaks.iter().zip(peaks) {
            if p > f32::from_bits(to.load(Relaxed)) {
                to.store(p.to_bits(), Relaxed);
            }
        }
    }
}

/// An open input; it closes when this is dropped.
pub struct LineIn {
    pub line: Arc<Line>,
    _stream: Option<output::Capture>,
}

impl LineIn {
    /// Open channels `pair` (0: 1 and 2) of `device` (None: the system's default). This may wait
    /// for the system to ask whether the app may listen, so not on the UI's thread.
    pub fn open(device: Option<&str>, pair: u8) -> Result<LineIn, String> {
        let line = Arc::new(Line::new(pair));
        let stream = output::Capture::open(device, line.clone(), line.error.clone())?;
        Ok(LineIn { line, _stream: Some(stream) })
    }

    /// An input without a device, for tests: [`Line::feed`] is its sound.
    pub fn offline(pair: u8) -> LineIn {
        LineIn { line: Arc::new(Line::new(pair)), _stream: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pair_of_an_input_is_kept_while_recording() {
        let line = Arc::new(Line::new(1));
        assert!(line.begin(44_100, 2).is_err(), "no channels 3 and 4");
        line.begin(44_100, 4).unwrap();
        assert_eq!(line.rate(), 44_100);
        line.set_gain(2.0);
        let mut out = vec![];
        line.push(&[0.9f32, 0.9, 0.1, -0.2]);
        assert_eq!(line.take(&mut out), 0);
        assert!(out.is_empty(), "not recording yet");
        assert_eq!(line.take_peaks(), [0.2, 0.4], "but the level shows");
        assert_eq!(line.take_peaks(), [0.0; 2]);

        line.set_recording(true);
        line.push(&[0i16, 0, 8192, -8192, 0, 0, 0, 16384]);
        line.take(&mut out);
        assert_eq!(out, [[0.5, -0.5], [0.0, 1.0]]);
        // A reader that sleeps too long is told what it missed.
        line.push(&vec![0f32; (QUEUE + 5) * 4]);
        out.clear();
        assert_eq!(line.take(&mut out), 5);
        assert_eq!(out.len(), QUEUE);
    }

    #[test]
    fn one_channel_is_on_both_sides() {
        let line = Arc::new(Line::new(0));
        line.begin(48_000, 1).unwrap();
        line.set_recording(true);
        line.push(&[0.25f32, f32::NAN]);
        let mut out = vec![];
        line.take(&mut out);
        assert_eq!(out, [[0.25; 2], [0.0; 2]]);
    }
}
