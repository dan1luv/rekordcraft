//! Ctrl+Shift+D: a small readout of how smoothly the window draws (frame rate, the slowest
//! frame, the CPU time of a frame, the GPU and its backend) and of the audio engine, for
//! reports of a jumpy waveform on someone else's machine.

use eframe::egui;
use std::collections::VecDeque;

pub struct Diag {
    pub on: bool,
    gpu: String,
    /// (time, gap since the frame before, CPU time of the frame before), the last 2 s.
    frames: VecDeque<(f64, f32, f32)>,
    /// The slowest drive scan of the last few, in ms.
    pub scan_ms: f32,
}

impl Diag {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let gpu = match cc.wgpu_render_state.as_ref() {
            Some(rs) => {
                let i = rs.adapter.get_info();
                format!("{} · {:?} · {:?} · driver {} {}", i.name, i.backend, i.device_type, i.driver, i.driver_info)
            }
            None => "no wgpu renderer".to_owned(),
        };
        Diag { on: false, gpu, frames: VecDeque::new(), scan_ms: 0.0 }
    }

    /// Call once a frame.
    pub fn frame(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::D)) {
            self.on = !self.on;
        }
        if !self.on {
            self.frames.clear();
            return;
        }
        let (now, dt) = ctx.input(|i| (i.time, i.unstable_dt));
        let cpu = frame.info().cpu_usage.unwrap_or(0.0);
        self.frames.push_back((now, dt, cpu));
        while self.frames.front().is_some_and(|f| now - f.0 > 2.0) {
            self.frames.pop_front();
        }
        let n = self.frames.len().max(1) as f32;
        let span = self.frames.back().map_or(0.0, |b| b.0) - self.frames.front().map_or(0.0, |f| f.0);
        let fps = if span > 0.0 { (self.frames.len() as f64 - 1.0) / span } else { 0.0 };
        let worst = self.frames.iter().map(|f| f.1).fold(0.0, f32::max) * 1000.0;
        let cpu_avg = self.frames.iter().map(|f| f.2).sum::<f32>() / n * 1000.0;
        let cpu_max = self.frames.iter().map(|f| f.2).fold(0.0, f32::max) * 1000.0;
        let e = crate::audio::engine();
        let text = format!(
            "{fps:.0} fps · slowest frame {worst:.0} ms · CPU per frame {cpu_avg:.1} ms (max {cpu_max:.1})\n\
             scale {:.2} · {}\n\
             audio: {} Hz · engine load {:.0} % · drive scan {:.0} ms",
            ctx.pixels_per_point(),
            self.gpu,
            e.sample_rate().map_or("—".to_owned(), |r| r.to_string()),
            e.cpu_load() * 100.0,
            self.scan_ms,
        );
        egui::Area::new(egui::Id::unique("diag")).anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-8.0, -28.0)).order(egui::Order::Tooltip).interactable(false).show(ctx, |ui| {
            egui::Frame::new().fill(egui::Color32::from_black_alpha(220)).inner_margin(6.0).corner_radius(3.0).show(ui, |ui| {
                ui.label(egui::RichText::new(text).monospace().size(11.0).color(egui::Color32::from_rgb(0x9f, 0xe8, 0x9f)));
            });
        });
        ctx.request_repaint();
    }
}
