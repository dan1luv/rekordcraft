//! The output stream: cpal calls [`Core::process`] for every device buffer.

use crate::Core;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

pub(crate) struct Output {
    _stream: cpal::Stream,
    pub rate: u32,
}

impl Output {
    pub fn open(device: Option<&str>, buffer: u32, mut core: Core) -> Result<Output, String> {
        let device = pick_device(device).ok_or("no audio output device")?;
        let config = device.default_output_config().map_err(|e| e.to_string())?;
        let mut cfg = config.config();
        let rate = cfg.sample_rate;
        let channels = cfg.channels as usize;
        cfg.buffer_size = if buffer > 0 { cpal::BufferSize::Fixed(buffer) } else { cpal::BufferSize::Default };
        let stream = device
            .build_output_stream::<f32, _, _>(cfg, move |out: &mut [f32], _| core.process(out, channels, rate), |e| eprintln!("audio stream error: {e}"), None)
            .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Output { _stream: stream, rate })
    }
}

/// Names of the audio outputs.
pub fn output_devices() -> Vec<String> {
    let host = cpal::default_host();
    host.output_devices().map(|ds| ds.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect()).unwrap_or_default()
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
