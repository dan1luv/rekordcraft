//! Plays a quiet 440 Hz tone on deck 1 for a second through the default output and prints
//! the engine's load and the master peak: a check that the output stream runs.

use rekordcraft_engine::deck::DeckCmd;
use rekordcraft_engine::{Channel, Engine};
use std::sync::Arc;

fn main() {
    let e = Engine::start(&rekordcraft_engine::OutputConfig { buffer: 256, ..Default::default() });
    if let Some(err) = e.error() {
        eprintln!("output failed: {err}");
        std::process::exit(1);
    }
    let rate = 44_100;
    let tone: Vec<f32> = (0..rate * 2).flat_map(|i| {
        let x = (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.05;
        [x, x]
    }).collect();
    e.send(Channel::Deck(1), DeckCmd::Load { samples: Arc::new(tone), rate });
    let d = e.deck(Channel::Deck(1));
    std::thread::sleep(std::time::Duration::from_millis(50));
    e.set(&d.play, 1.0);
    std::thread::sleep(std::time::Duration::from_millis(1000));
    println!(
        "rate {:?}, playing {}, position {:.3}, master peak {:?}, load {:.4}",
        e.sample_rate(),
        d.play.get(),
        d.playposition.get(),
        e.take_master_peak(),
        e.cpu_load()
    );
}
