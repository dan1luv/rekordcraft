//! The output stream: cpal calls [`Core::process`] for every device buffer.

use crate::mic::Input;
use crate::Core;
use crossbeam_queue::ArrayQueue;
use std::sync::atomic::{AtomicU16, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample};

pub(crate) struct Output {
    _stream: cpal::Stream,
    pub rate: u32,
    pub channels: u16,
}

impl Output {
    /// Open `device` with at least `channels` output channels (the default config when it has
    /// enough, else the widest one at the default sample rate).
    pub fn open(device: Option<&str>, buffer: u32, channels: u16, core: Arc<Mutex<Core>>) -> Result<Output, String> {
        let device = pick_device(device).ok_or("no audio output device")?;
        let config = device.default_output_config().map_err(|e| e.to_string())?;
        let mut cfg = config.config();
        if cfg.channels < channels {
            let rate = cfg.sample_rate;
            let wider = device
                .supported_output_configs()
                .map_err(|e| e.to_string())?
                .filter(|c| c.sample_format() == cpal::SampleFormat::F32 && c.channels() >= channels && c.min_sample_rate() <= rate && c.max_sample_rate() >= rate)
                .min_by_key(|c| c.channels());
            if let Some(c) = wider {
                cfg.channels = c.channels();
            }
        }
        let rate = cfg.sample_rate;
        let channels = cfg.channels as usize;
        let n_channels = cfg.channels;
        cfg.buffer_size = if buffer > 0 { cpal::BufferSize::Fixed(buffer) } else { cpal::BufferSize::Default };
        let stream = device
            .build_output_stream::<f32, _, _>(
                cfg,
                // Only a reopen holds the lock, and only between two streams: never waited on.
                move |out: &mut [f32], info| match core.try_lock() {
                    Ok(mut c) => {
                        let t = info.timestamp();
                        c.set_latency(t.playback.duration_since(t.callback));
                        c.process(out, channels, rate);
                    }
                    Err(_) => out.fill(0.0),
                },
                |e| eprintln!("audio stream error: {e}"),
                None,
            )
            .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Output { _stream: stream, rate, channels: n_channels })
    }
}

/// Names of the audio outputs.
pub fn output_devices() -> Vec<String> {
    let host = cpal::default_host();
    host.output_devices().map(|ds| ds.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect()).unwrap_or_default()
}

/// The most output channels `device` (None: the default) offers.
pub fn output_channels(device: Option<&str>) -> u16 {
    let Some(d) = pick_device(device) else { return 0 };
    let default = d.default_output_config().map(|c| c.channels()).unwrap_or(0);
    d.supported_output_configs().map(|cs| cs.map(|c| c.channels()).max().unwrap_or(0)).unwrap_or(0).max(default)
}

/// The output `device` names (else the default): its name and sample rate.
pub fn output_info(device: Option<&str>) -> Option<(String, u32)> {
    let d = pick_device(device)?;
    let name = d.description().ok().map(|x| x.name().to_string()).unwrap_or_default();
    let rate = d.default_output_config().ok()?.sample_rate();
    Some((name, rate))
}

fn pick_device(want: Option<&str>) -> Option<cpal::Device> {
    let host = cpal::default_host();
    if let Some(name) = want {
        if let Some(d) = host.output_devices().ok()?.find(|d| d.description().ok().is_some_and(|x| x.name() == name)) {
            return Some(d);
        }
    }
    host.default_output_device()
}

/// Frames PC MASTER OUT's queue holds: 0.5 s at 48 kHz.
pub(crate) const MIRROR_FRAMES: usize = 24_000;

/// PC MASTER OUT: a second stream that plays the master the main output renders, resampled
/// to its own rate. The two devices' clocks drift apart; the queue is kept short by dropping
/// frames when it grows and filled with silence when it runs dry.
pub(crate) struct Mirror {
    _stream: cpal::Stream,
}

impl Mirror {
    pub fn open(device: Option<&str>, q: Arc<ArrayQueue<[f32; 2]>>, src_rate: impl Fn() -> u32 + Send + 'static) -> Result<Mirror, String> {
        let device = pick_device(device).ok_or("no audio output device")?;
        let cfg = device.default_output_config().map_err(|e| e.to_string())?.config();
        let rate = cfg.sample_rate;
        let channels = usize::from(cfg.channels.max(1));
        // Reading position between `a` and `b` (the last two frames taken).
        let (mut a, mut b, mut frac) = ([0.0f32; 2], [0.0f32; 2], 0.0f64);
        let mut primed = false;
        let stream = device
            .build_output_stream::<f32, _, _>(
                cfg,
                move |out: &mut [f32], _| {
                    let frames = out.len() / channels;
                    // Keep about 3 buffers queued: drop what is beyond 6, wait for 2 to start.
                    let keep = (frames * 6).max(1024);
                    while q.len() > keep {
                        let _ = q.pop();
                    }
                    if !primed {
                        primed = q.len() >= frames * 2;
                    }
                    let step = f64::from(src_rate()) / f64::from(rate.max(1));
                    for fr in out.chunks_exact_mut(channels) {
                        let (l, r) = if primed {
                            frac += step;
                            while frac >= 1.0 {
                                frac -= 1.0;
                                a = b;
                                match q.pop() {
                                    Some(f) => b = f,
                                    None => {
                                        primed = false;
                                        b = [0.0; 2];
                                    }
                                }
                            }
                            let t = frac as f32;
                            (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t)
                        } else {
                            (0.0, 0.0)
                        };
                        fr.fill(0.0);
                        if channels == 1 {
                            fr[0] = 0.5 * (l + r);
                        } else {
                            fr[0] = l;
                            fr[1] = r;
                        }
                    }
                },
                |e| eprintln!("PC master out stream error: {e}"),
                None,
            )
            .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Mirror { _stream: stream })
    }
}

/// The system's default output's name.
pub fn default_output() -> Option<String> {
    cpal::default_host().default_output_device()?.description().ok().map(|x| x.name().to_string())
}

/// Where an input's sound goes.
pub(crate) trait Sink: Send + 'static {
    /// The stream is about to start; an error keeps it from it.
    fn begin(&self, rate: u32, channels: u16) -> Result<(), String>;
    /// Interleaved frames, on the input's own thread.
    fn push<T: SizedSample>(&self, data: &[T])
    where
        f32: FromSample<T>;
}

/// One channel of an input for the microphone.
pub(crate) struct Mic {
    pub to: Arc<Input>,
    pub channel: u16,
    /// Channels in a frame.
    pub of: AtomicU16,
}

impl Sink for Mic {
    fn begin(&self, rate: u32, channels: u16) -> Result<(), String> {
        self.of.store(channels.max(1), Relaxed);
        self.to.begin(rate);
        Ok(())
    }

    fn push<T: SizedSample>(&self, data: &[T])
    where
        f32: FromSample<T>,
    {
        let channels = usize::from(self.of.load(Relaxed));
        let k = usize::from(self.channel).min(channels - 1);
        self.to.push(data.chunks_exact(channels).map(|f| f32::from_sample_(f[k])));
    }
}

/// An open input's stream.
pub(crate) struct Capture {
    _stream: cpal::Stream,
}

impl Capture {
    pub fn open(device: Option<&str>, to: impl Sink, error: Arc<Mutex<Option<String>>>) -> Result<Capture, String> {
        let device = pick_input(device).ok_or("it is not connected")?;
        let config = device.default_input_config().map_err(|e| e.to_string())?;
        let cfg = config.config();
        to.begin(cfg.sample_rate, cfg.channels)?;
        let stream = match config.sample_format() {
            SampleFormat::F32 => capture::<f32>(&device, cfg, to, error),
            SampleFormat::I16 => capture::<i16>(&device, cfg, to, error),
            SampleFormat::I32 => capture::<i32>(&device, cfg, to, error),
            f => Err(format!("its format ({f}) is not supported")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Capture { _stream: stream })
    }
}

fn capture<T: SizedSample>(device: &cpal::Device, cfg: cpal::StreamConfig, to: impl Sink, error: Arc<Mutex<Option<String>>>) -> Result<cpal::Stream, String>
where
    f32: FromSample<T>,
{
    let data = move |x: &[T], _: &cpal::InputCallbackInfo| to.push(x);
    let failed = move |e: cpal::Error| {
        eprintln!("audio input error: {e}");
        // A late buffer is not the end of it.
        if !matches!(e.kind(), ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated | ErrorKind::PermissionDenied) {
            return;
        }
        if let Ok(mut x) = error.lock() {
            *x = Some(e.to_string());
        }
    };
    device.build_input_stream::<T, _, _>(cfg, data, failed, None).map_err(|e| e.to_string())
}

/// Names of the audio inputs.
pub fn input_devices() -> Vec<String> {
    let host = cpal::default_host();
    host.input_devices().map(|ds| ds.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect()).unwrap_or_default()
}

/// How many channels an input (None: the default) has.
pub fn input_channels(device: Option<&str>) -> u16 {
    pick_input(device).and_then(|d| d.default_input_config().ok()).map_or(0, |c| c.channels())
}

/// The input by name; one that is not there is not replaced by another.
fn pick_input(want: Option<&str>) -> Option<cpal::Device> {
    let host = cpal::default_host();
    match want {
        Some(name) => host.input_devices().ok()?.find(|d| d.description().ok().is_some_and(|x| x.name() == name)),
        None => host.default_input_device(),
    }
}
